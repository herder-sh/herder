import Herder
import SwiftUI

/// What a personal agent's chat shows of its session: a conversation between the person and
/// their agent (`docs/specs/personal-agent.md`, Decided in P39.15). The client core decides it
/// for every app (`agentTurnAfter`, `agentItemView`); this keeps its answers as the events are
/// folded, so the transcript, built again on every token a turn streams, only looks them up.
/// A session that is no personal agent's has none, and none of its events are asked about.
struct AgentChat {
    /// Whether the person asked to see everything the agent does, in its chat's menu.
    static let activityKey = "showAgentActivity"

    /// The latest turn.
    private(set) var turn: AgentTurn?
    /// Each turn, by its id.
    private(set) var turns: [TurnId: AgentTurn] = [:]
    /// The last message the chat shows of the agent's.
    private(set) var said: String?
    /// How many turns ended with something for the person, failed ones aside.
    private(set) var answers = 0

    private var views: [TurnId: AgentView] = [:]
    /// How each item shows, and what a folded one's line says, by "turn/item"; none for the
    /// items of a hidden turn.
    private var items: [String: (view: AgentView, line: String)] = [:]
    /// The latest turn's items, which show differently as the turn does.
    private var current: [Item] = []
    /// The turn each event that is no item came in, by its number, and each helper was started in.
    private var events: [UInt64: TurnId] = [:]
    private var helpers: [SessionId: TurnId] = [:]

    init() {}

    /// The chat from the middle of its journal. Who started the turn it opens in is not known:
    /// it counts as a note's, so that a quiet one does not show until the rest has loaded.
    static var partial: AgentChat {
        var chat = AgentChat()
        chat.turn = AgentTurn(turnId: "", noted: true, person: false, prompted: false, reached: false, ended: true,
                              reply: nil, quiet: false)
        return chat
    }

    mutating func fold(_ event: Event) {
        guard let next = agentTurnAfter(turn: turn, event: event) else { return }
        let changed = next != turn
        if next.turnId != turn?.turnId { current = [] }
        let before = turns[next.turnId]
        turn = next
        if changed {
            turns[next.turnId] = next
            let view = agentTurnView(turn: next)
            let was = views.updateValue(view, forKey: next.turnId)
            // An item shows by its turn's view and, in a folded turn, by which message is its last.
            if was != nil, was != view || view == .folded { for item in current { show(item, in: next) } }
            if next.ended, before?.ended != true, view != .hidden {
                // One set aside for a newer message, or stopped, answered nothing.
                if case .turnCompleted = event.body { answers += 1 }
            }
        }
        switch event.body {
        case .itemAdded(let item):
            guard item.parentCallId == nil else { break }
            current.append(item)
            show(item, in: next)
        case .childSpawned(let child, _, _):
            if !next.ended { helpers[child] = next.turnId }
        default:
            if !next.ended { events[event.seq] = next.turnId }
        }
    }

    /// Takes what streams now, after the events that came with it.
    mutating func stream(_ streaming: [Item]) {
        for item in streaming where item.parentCallId == nil {
            if let turn = turns[item.turnId] { show(item, in: turn, streaming: true) }
        }
    }

    private mutating func show(_ item: Item, in turn: AgentTurn, streaming: Bool = false) {
        guard views[turn.turnId] != .hidden else { return }
        let view = agentItemView(turn: turn, item: item)
        items["\(item.turnId)/\(item.id)"] = (view, view == .folded ? noteLine(item: item) : "")
        if !streaming, view == .shown, case .assistantMessage(let text) = item.body { said = text }
    }

    /// How the chat shows the turn, hidden while nothing of it is known.
    func view(of turn: TurnId) -> AgentView { views[turn] ?? .hidden }

    /// How the chat shows `item`, complete or streaming.
    func view(of item: Item) -> AgentView {
        view(of: item.turnId) == .hidden ? .hidden : items["\(item.turnId)/\(item.id)"]?.view ?? .hidden
    }

    /// What the line of `item`, a folded note, says.
    func line(of item: Item) -> String { items["\(item.turnId)/\(item.id)"]?.line ?? "" }

    /// Whether the chat shows `entry`, one of the transcript's that is no item: a failure
    /// always, a child's report never, and anything else unless it came in a hidden turn.
    func shows(_ entry: LogEntry) -> Bool {
        let turn: TurnId?
        switch entry {
        case .item, .failure: return true
        case .report: return false
        case .notice(let notice): turn = events[notice.id]
        case .handoff(let handoff): turn = events[handoff.id]
        case .question(let question): turn = events[question.seq]
        case .artifact(let artifact): turn = events[artifact.id]
        case .child(let sessionId, _): turn = helpers[sessionId]
        }
        return turn.map { view(of: $0) != .hidden } ?? true
    }

    /// How the turn running now shows; `nil` between turns, and until the prompt of the next is known.
    var running: AgentView? { turn.flatMap { $0.ended ? nil : view(of: $0.turnId) } }
}

extension SessionModel {
    /// The last events of `key`'s journal alone; `ofAgent` when it is a personal agent's, which
    /// its first event says.
    init(key: SessionKey, latest events: [Event], ofAgent: Bool) {
        self.init(key: key)
        if ofAgent { agent = .partial }
        apply(SessionUpdate(events: events, streaming: []))
    }

    /// How many of the person's messages say exactly `prompt`.
    func times(asked prompt: String) -> Int { log.count { $0.asks(prompt) } }

    /// The agent's reply to the last of the person's messages that says `prompt`, once the turn
    /// it came in, or one that ran it again, has ended with one.
    func answer(to prompt: String) -> String? {
        guard let agent, let asked = log.lastIndex(where: { $0.asks(prompt) }), case .item(let message) = log[asked] else { return nil }
        for case .item(let item) in log[asked...] {
            guard case .assistantMessage(let text) = item.body, let turn = agent.turns[item.turnId],
                  turn.ended, turn.reply == item.id, turn.turnId == message.turnId || !turn.prompted,
                  !log.contains(where: { if case .failure(let failure) = $0 { failure.turnId == turn.turnId } else { false } })
            else { continue }
            return text
        }
        return nil
    }

    /// The prompts of `queue` its view lists: a personal agent's leaves out the notes that wait,
    /// unless the person asked to see the agent's `activity`.
    func listed(_ queue: [QueuedPrompt], activity: Bool) -> [QueuedPrompt] {
        agent == nil || activity ? queue : queue.filter { $0.agentMessage == nil }
    }

    /// Whether its view says that a turn runs, and offers to stop it. A personal agent's says it
    /// of a turn its chat hides only while a message of the person's waits behind it, in
    /// `queue` or on its way.
    func working(_ queue: [QueuedPrompt], activity: Bool) -> Bool {
        guard let turn else { return false }
        guard let agent, !activity, agent.view(of: turn) == .hidden else { return true }
        return outbox.contains(where: \.pending) || queue.contains { $0.agentMessage == nil }
    }

    /// The state its view's header says: the session's, but a personal agent's at rest while its
    /// chat hides what runs, and until the prompt of a turn about to start says which it is.
    func headerState(_ queue: [QueuedPrompt], activity: Bool) -> SessionState {
        guard agent != nil, !activity, state == .running, !working(queue, activity: activity) else { return state }
        return .idle
    }

    /// What its view's composer asks for while nothing is typed, given its queue.
    func composerHint(_ queue: [QueuedPrompt], activity: Bool) -> String {
        if case .question(_, let choices, _) = questions.first?.kind {
            return choices.isEmpty ? "Type an answer…" : "Type your own answer…"
        }
        if status == .needsLogin { return "Messages you send now wait with the others" }
        let working = working(queue, activity: activity)
        if parent != nil { return working ? "Queue a message for this child session…" : "Message this child session…" }
        return working ? "Queue a follow-up…" : "Ask for changes or send a follow-up"
    }
}

extension SessionModel {
    /// What the composer of the person's agent, called `name`, asks for: as any session's, but at
    /// rest a message to it.
    func agentHint(_ queue: [QueuedPrompt], activity: Bool, name: String) -> String {
        let rests = questions.isEmpty && status != .needsLogin && !working(queue, activity: activity)
        return rests ? "Message \(name)" : composerHint(queue, activity: activity)
    }
}

/// A note the agent answered, as one quiet line that opens to the note itself.
struct NoteLine: View {
    let id: String
    let line: String
    let text: String
    @Environment(\.transcriptExpanded) private var expanded

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p8) {
            Disclosure(title: line, id: id)
                .accessibilityLabel("Note to your agent: \(line)")
                .accessibilityIdentifier("agent-note")
            if expanded.wrappedValue.contains(id) { QuotedPrompt(text: text) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private extension LogEntry {
    /// Whether it is the person's message `prompt`.
    func asks(_ prompt: String) -> Bool {
        guard case .item(let item) = self, item.parentCallId == nil, item.agentMessage == nil,
              case .userMessage(let text, _) = item.body else { return false }
        return text == prompt
    }
}
