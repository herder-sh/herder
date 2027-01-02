import Foundation
import Herder
import SwiftUI

// The person's pending asks (docs/specs/asks.md, "Where the asks show"): the hubs keep one list
// of the approvals and questions that wait for the person, and every surface reads it, so an
// answer anywhere clears the ask everywhere.

/// One of a hub's `pending_asks`, with the hub that listed it, which `answer_ask` goes through.
struct HubAsk: Identifiable, Hashable {
    let hub: HostId
    let ask: PendingAsk

    /// The session and the request: two hubs that list one ask list it once.
    var id: String { "\(ask.sessionId)/\(requestId)" }

    /// The ask as asked this once: a provider's request ids can start over with each of its
    /// processes, so a later ask of the session may have the same `id`.
    var asking: String { "\(id)/\(ask.askedAt)" }

    /// The session that asks, on the machine it runs on.
    var origin: SessionKey { SessionKey(hostId: ask.hostId, sessionId: ask.sessionId) }

    var requestId: String {
        switch ask.request {
        case .approval(let id, _, _, _): id
        case .question(let id, _, _, _): id
        }
    }

    var isQuestion: Bool {
        if case .question = ask.request { return true }
        return false
    }

    /// A secret's request: its value goes only through the session's own sheet.
    var isSecret: Bool {
        if case .approval(_, _, let secret, let request) = ask.request { return secret != nil || request != nil }
        return false
    }

    var askedAt: Date { Timestamp.date(ask.askedAt) ?? .distantPast }

    /// What the session is called: its title, else its task's.
    var title: String { ask.title.map(CardWords.oneLine).flatMap { $0.isEmpty ? nil : $0 } ?? "Untitled session" }

    /// The ask's one line: the approval's summary, or the question's first line.
    var line: String {
        switch ask.request {
        case .approval(_, let summary, let secret, let request):
            if let secret { return "Store the secret \(secret.name)" }
            if let request { return "Give the secret \(request.name)" }
            return CardWords.oneLine(summary)
        case .question(_, let text, _, _):
            let line = AgentLine.plain(text)
            return line.isEmpty ? "Asks you a question" : line
        }
    }

    /// Its glyph, beside its line.
    var symbol: String {
        if isSecret { return "key" }
        return isQuestion ? "questionmark.bubble" : "hand.raised"
    }

    /// How it is answered in place.
    var answer: AskAnswer {
        switch ask.request {
        case .approval:
            return isSecret ? .open : .allowDeny
        case .question(_, _, let choices, let multiSelect):
            if choices.isEmpty { return .reply }
            if multiSelect || choices.count > AskAnswer.mostChoices
                || choices.contains(where: { $0.count > AskAnswer.longestChoice }) { return .open }
            return .choices(choices)
        }
    }

    /// The command that sends `decision` for an approval, or `answer` for a question.
    func body(allow: Bool) -> SessionAnswerBody {
        .approval(approvalId: requestId, decision: allow ? .allow : .deny)
    }

    func body(_ answer: Answer) -> SessionAnswerBody {
        .question(questionId: requestId, answer: answer)
    }
}

/// How an ask is answered where it shows.
enum AskAnswer: Equatable {
    /// Allow and Deny.
    case allowDeny
    /// A question's choices, each a button that answers it.
    case choices([String])
    /// A question with no choices: a reply field.
    case reply
    /// Opens the session, whose own card answers it: a secret's request, or a question too
    /// big to answer in a row (many or long choices, or several to pick).
    case open

    static let mostChoices = 4
    static let longestChoice = 32
}

extension Fleet {
    /// The asks of every hub this device is on and connected to, each once, the oldest first.
    /// Empty with no hub: a hub's list is empty while it is not connected.
    var pendingAsks: [HubAsk] {
        Self.asks(machines)
    }

    nonisolated static func asks(_ machines: [Machine]) -> [HubAsk] {
        var seen: Set<String> = []
        var asks: [HubAsk] = []
        for hub in machines where hub.isHub && hub.connection == .connected {
            for pending in hub.pendingAsks {
                let ask = HubAsk(hub: hub.hostId, ask: pending)
                if seen.insert(ask.id).inserted { asks.append(ask) }
            }
        }
        return asks.sorted { (a: HubAsk, b: HubAsk) -> Bool in
            a.askedAt != b.askedAt ? a.askedAt < b.askedAt : a.id < b.id
        }
    }

    /// Whether a hub this device is on is connected: then only the asks on its list wait for the person.
    var hubConnected: Bool { machines.contains { $0.isHub && $0.connection == .connected } }

    /// Sends `answer` to `ask` through the hub that listed it, and forgets what was typed to it
    /// once taken; a refusal is thrown.
    func answerAsk(_ ask: HubAsk, _ answer: SessionAnswerBody) async throws {
        try await client.answerAsk(hub: ask.hub, hostId: ask.ask.hostId, sessionId: ask.ask.sessionId, answer: answer)
        askReplies[ask.asking] = nil
    }

    /// The session that asks, as the lists have it: its own machine's copy, else a hub's.
    func key(of ask: HubAsk) -> SessionKey {
        let origin = ask.origin
        let shown = listed(origin)
        if shown != origin { return shown }
        if machines.contains(where: { $0.hostId == origin.hostId && $0.sessions.contains { $0.sessionId == origin.sessionId } }) {
            return origin
        }
        let copy = machines.first { machine in
            machine.sessions.contains { $0.sessionId == origin.sessionId && ($0.hostId ?? machine.hostId) == origin.hostId }
        }
        return copy.map { SessionKey(hostId: $0.hostId, sessionId: origin.sessionId) } ?? origin
    }

    /// Opens the session that asks, where its own card answers everything.
    func open(_ ask: HubAsk) {
        AppCommands.shared.send(.openSession(key(of: ask)))
    }
}

/// An ask's one line: its glyph and what it asks.
struct AskLine: View {
    let ask: HubAsk
    var font = Theme.meta
    /// Off where the row has its glyph already.
    var glyph = true

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.p6) {
            if glyph { Image(systemName: ask.symbol).foregroundStyle(Theme.secondary).accessibilityHidden(true) }
            Text(ask.line).foregroundStyle(Theme.secondary).lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
        }
        .font(font)
    }
}

/// An ask's answer in place, as plain small buttons: Deny and Allow for an approval, a
/// question's choices or a reply field, or Open for what only the session's own card answers.
/// While an answer is on its way every button waits; a refusal is said under them. Once the
/// hub took it, they stay disabled until the hub's list drops the ask.
struct AskAnswers: View {
    let fleet: Fleet
    let ask: HubAsk
    /// Opens the session; the Fleet's way by default.
    var open: (() -> Void)?
    /// On the agent's line: one row, no reply field and no refusal under it (Open instead).
    var compact = false
    /// The ask shown now (`asking`): a send's own copy of the view keeps the ask it was for.
    @State private var shown: String?
    /// The asks with an answer on its way, by `asking`: shown again meanwhile, one still waits.
    @State private var sending: Set<String> = []
    @State private var sent = false
    @State private var refusal: String?
    @State private var reply = ""
    @Environment(\.touchLayout) private var touch

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p6) {
            buttons
                // Small on the Mac, as a card's quiet button; a touch screen's own size on iOS.
                .controlSize(touch && !compact ? .regular : .small)
                .disabled(sending.contains(ask.asking) || sent)
            if let refusal, !compact {
                Text(refusal).font(Theme.meta).foregroundStyle(Theme.failure)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .onAppear {
            shown = ask.asking
            reply = fleet.askReplies[ask.asking] ?? ""
        }
        .onChange(of: ask.asking) {
            shown = ask.asking
            sent = false
            refusal = nil
            reply = fleet.askReplies[ask.asking] ?? ""
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ask-\(ask.id)")
    }

    @ViewBuilder private var buttons: some View {
        switch compact ? compactAnswer : ask.answer {
        case .allowDeny:
            HStack(spacing: Space.p6) {
                Button("Deny") { send(ask.body(allow: false)) }.buttonStyle(.secondary)
                Button("Allow") { send(ask.body(allow: true)) }.buttonStyle(.secondary)
            }
            .fixedSize()
        case .choices(let choices):
            FlowLayout(spacing: Space.p6) {
                ForEach(Array(choices.enumerated()), id: \.offset) { index, choice in
                    Button(choice) { send(ask.body(.choice(index: UInt32(index)))) }
                        .buttonStyle(.secondary)
                        .lineLimit(1)
                }
            }
        case .reply:
            HStack(spacing: Space.p6) {
                TextField("Reply", text: typed, prompt: Text("Reply").foregroundStyle(Theme.tertiary))
                    .textFieldStyle(.plain)
                    .font(Theme.body)
                    .foregroundStyle(Theme.text)
                    .padding(.horizontal, Space.p8)
                    .frame(minHeight: ControlHeight.sm)
                    .surface(radius: Radius.sm, fill: Theme.field, border: Theme.strokeStrong)
                    .onSubmit(sendReply)
                    .accessibilityIdentifier("ask-reply-\(ask.id)")
                Button("Send", action: sendReply).buttonStyle(.secondary)
                    .disabled(reply.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        case .open:
            Button("Open") { (open ?? { fleet.open(ask) })() }.buttonStyle(.secondary).fixedSize()
        }
    }

    /// On the agent's line only an approval and a question of two short choices answer in
    /// place, as the line answers the agent's own; the rest opens.
    private var compactAnswer: AskAnswer {
        switch ask.answer {
        case .allowDeny: .allowDeny
        case .choices(let choices) where choices.count == 2 && choices.allSatisfy({ $0.count <= AgentLine.longestChoice }):
            .choices(choices)
        default: .open
        }
    }

    /// The reply, kept by the Fleet as it is typed.
    private var typed: Binding<String> {
        Binding { reply } set: {
            reply = $0
            fleet.askReplies[ask.asking] = $0
        }
    }

    private func sendReply() {
        let text = reply.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        send(ask.body(.text(text: text)))
    }

    private func send(_ answer: SessionAnswerBody) {
        let asked = ask
        sending.insert(asked.asking)
        refusal = nil
        Task {
            var failure: String?
            do {
                try await fleet.answerAsk(asked, answer)
            } catch {
                failure = "Couldn’t answer: \(describe(error))"
            }
            sending.remove(asked.asking)
            // Shown for another ask meanwhile, the view keeps that ask's state.
            guard shown == asked.asking else { return }
            sent = failure == nil
            refusal = failure
            // The agent's line has no room to say why: the session does.
            if failure != nil, compact { (open ?? { fleet.open(asked) })() }
        }
    }
}

/// An ask as a row of a list: its glyph, the session's title, the ask's line and its answer.
/// A project's view lists its sessions' asks so above its tasks; a tap on the title opens the
/// session.
struct AskRow: View {
    let fleet: Fleet
    let ask: HubAsk
    /// What it says under the title before the ask: where it runs, when a list needs it.
    var context = ""
    var open: (() -> Void)?

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            // In a task row's glyph column, quiet as on a task's card.
            Image(systemName: ask.symbol)
                .font(.system(size: 12))
                .foregroundStyle(Theme.secondary)
                .frame(width: 16, height: 16)
                .padding(.top, 1)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: Space.p6) {
                HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                    Button { (open ?? { fleet.open(ask) })() } label: {
                        Text(ask.title).font(Theme.title).foregroundStyle(Theme.text).lineLimit(2)
                            .multilineTextAlignment(.leading)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .accessibilityHint("Opens the session")
                    RelativeTime(date: ask.askedAt).font(Theme.meta).foregroundStyle(Theme.tertiary).fixedSize()
                        .accessibilityHidden(true)
                }
                if !context.isEmpty {
                    Text(context).font(Theme.meta).foregroundStyle(Theme.tertiary).lineLimit(1)
                }
                AskLine(ask: ask, font: Theme.body, glyph: false)
                AskAnswers(fleet: fleet, ask: ask, open: open)
            }
        }
        .padding(.vertical, Space.p8)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ask-row-\(ask.id)")
    }
}

/// An ask's row in a task list, inset as the list's task rows are (`TaskListRow`), and drawn
/// again only when its ask changes.
struct AskListRow: View, Equatable {
    let fleet: Fleet
    let ask: HubAsk
    let open: () -> Void

    var body: some View {
        AskRow(fleet: fleet, ask: ask, open: open).taskListRow()
    }

    nonisolated static func == (a: Self, b: Self) -> Bool {
        MainActor.assumeIsolated { a.ask == b.ask && a.fleet === b.fleet }
    }
}
