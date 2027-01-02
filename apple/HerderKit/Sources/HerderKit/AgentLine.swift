import Herder
import SwiftUI

/// What the line at the foot of every page says of the person's agent (`docs/specs/personal-agent.md`,
/// Decided in P39.20): the first of its states that holds. The line opens the agent's chat.
struct AgentLine: Equatable {
    enum Tone {
        case quiet, news, attention, failure

        var color: Color {
            switch self {
            case .quiet: Theme.tertiary
            case .news: Theme.text
            case .attention: Theme.attention
            case .failure: Theme.failure
            }
        }
    }

    /// What answers a request beside the text.
    enum Act: Equatable {
        /// A question's own choices, each answering it.
        case choices([String])
        /// Opens the chat, whose card has the question and all its choices.
        case answer
        /// Opens the chat, whose card has the approval with what it allows. Never the approval itself.
        case review
        /// A pending ask of another session's from the hub's list, answered as its row answers it
        /// (`AskAnswers`): Allow and Deny, two short choices, or Open.
        case ask
    }

    let text: String
    var tone = Tone.quiet
    /// The state the agent's mark carries: only one the person has to act on.
    var badge: SessionState?
    var act: Act?
    var request: PendingRequest?
    /// The hub's pending ask it names, while the agent has no request of its own.
    var ask: HubAsk?

    /// The longest choice that fits the line as a button.
    static let longestChoice = 20

    /// Whether there is a line: an agent session is listed, its hub connected or not, or the hub
    /// runs agents and has none for the person now.
    @MainActor static func shows(_ fleet: Fleet) -> Bool {
        fleet.lists.agent != nil || fleet.personalAgent?.enabled == true
    }

    /// The line now, or `nil` for none.
    @MainActor static func now(_ fleet: Fleet) -> AgentLine? {
        guard shows(fleet) else { return nil }
        guard let agent = fleet.lists.agent else { return absent(waiting: fleet.personalAgent?.waiting) }
        if let request = request(of: agent.key, in: fleet) { return asking(request) }
        if let ask = fleet.pendingAsks.first { return asking(ask) }
        let session = fleet.session(agent.key)
        if agent.state == .needsYou || agent.state == .error {
            return AgentLine(text: session?.stateLabel ?? agent.state.label,
                             tone: agent.state == .error ? .failure : .attention, badge: agent.state)
        }
        // By the mark, not the state: a quiet turn that runs leaves an unseen answer unseen.
        if fleet.done.keys.contains(where: { $0 == agent.key || fleet.listed($0) == agent.key }), let said = session?.lastMessage {
            return AgentLine(text: plain(said), tone: .news)
        }
        if agent.state == .waiting { return AgentLine(text: agent.state.label) }
        if session?.agentState(fleet.queue(of: agent.key), activity: false) == .running {
            return AgentLine(text: "Working…")
        }
        return AgentLine(text: following(fleet.agentFollows ?? 0))
    }

    /// The line while `request`, the agent's or a helper's, waits for the person.
    static func asking(_ request: PendingRequest) -> AgentLine {
        switch request.kind {
        case .approval:
            return AgentLine(text: "Needs your approval", tone: .attention, badge: .needsYou, act: .review, request: request)
        case .question(let question, let choices, let multiSelect):
            let simple = choices.count == 2 && choices.allSatisfy { $0.count <= longestChoice }
                && !multiSelect && request.more == 0 && request.step == nil
            return AgentLine(text: plain(question), tone: .attention, badge: .needsYou,
                             act: simple ? .choices(choices) : .answer, request: request)
        }
    }

    /// The line while `ask`, the oldest on the hub's list, waits for the person and the agent has
    /// no request of its own: which session asks, and what.
    static func asking(_ ask: HubAsk) -> AgentLine {
        AgentLine(text: "\(ask.title): \(ask.line)", tone: .news, act: .ask, ask: ask)
    }

    /// The first line of `text` without its Markdown marks.
    static func plain(_ text: String) -> String {
        let line = firstLine(text).replacing(/^(#{1,6}\s+|>\s*|[-*+]\s+)/, with: "")
        return String(MarkdownText.markdown(line).characters)
    }

    /// The line while no agent runs: why, as the hub says it.
    static func absent(waiting: String?) -> AgentLine {
        waiting.map { AgentLine(text: "Waiting: \($0)") } ?? AgentLine(text: "Starting…")
    }

    static func following(_ sessions: Int) -> String {
        switch sessions {
        case 0: "Ready"
        case 1: "Following 1 session"
        default: "Following \(sessions) sessions"
        }
    }

    /// The request the line shows: the agent's own, else the oldest of its helpers' that reached
    /// the person.
    @MainActor static func request(of agent: SessionKey, in fleet: Fleet) -> PendingRequest? {
        fleet.lists.requests.first { $0.session.key == agent } ?? fleet.lists.requests(under: agent).last
    }

    /// The sessions on `ledger`'s unfinished tasks, each once.
    static func followed(_ ledger: [LedgerEntry]) -> Int {
        let unfinished = ledger.filter { [.open, .active, .checking, .blocked].contains($0.spec.status) }
        return Set(unfinished.flatMap { $0.spec.sessions.map { SessionKey(hostId: $0.hostId, sessionId: $0.sessionId) } }).count
    }
}

extension Fleet {
    /// Asks the hub how many sessions the person's agent follows when the agent is first listed
    /// and each time its turn ends, which is when its ledger has changed.
    func askAgentFollows() {
        guard let hub = agentHub, let agent = lists.agent else {
            agentFollowsAsked = nil
            return
        }
        let asked = AgentFollowsAsked(hub: hub, session: agent.key, running: agent.state == .running)
        let before = agentFollowsAsked
        guard asked != before else { return }
        agentFollowsAsked = asked
        // A turn that starts changes nothing yet.
        if let before, asked.running, before.hub == hub, before.session == agent.key { return }
        Task {
            do {
                if case .ledger(let entries) = try await client.send(hostId: hub, command: .listLedger) {
                    agentFollows = AgentLine.followed(entries)
                }
            } catch HerderError.Rejected(_) {
                // A hub that refuses it does so again.
            } catch where agentFollowsAsked == asked {
                agentFollowsAsked = nil
            } catch {}
        }
    }
}

/// What `Fleet.askAgentFollows` last asked for, and whether the agent's turn ran then.
struct AgentFollowsAsked: Equatable {
    let hub: HostId
    let session: SessionKey
    let running: Bool
}

/// The herder page a message from the agent's chat names: none, unless the person adds the one
/// behind the chat in its attach menu.
struct AgentPage {
    /// The page behind the chat; `nil` for one with nothing to name.
    var behind: String?
    /// The one the person added, for their next message.
    var added: String?
    var add: (String?) -> Void = { _ in }

    /// What the attach menu offers: the page behind, unless the message names it already.
    var offered: String? { behind == added ? nil : behind }

    /// What the menu's item says; a long name is cut, as a menu is as wide as its items.
    static func title(_ name: String) -> String {
        "This page: \(name.count > 40 ? name.prefix(39).trimmingCharacters(in: .whitespaces) + "…" : name)"
    }

    /// `text` as sent to the agent with the page `name` on screen. A command keeps its words alone.
    static func adding(_ name: String?, to text: String) -> String {
        guard let name, !text.hasPrefix("/") else { return text }
        return text + (text.isEmpty ? "" : "\n\n") + "(On screen in herder: \(name))"
    }

    /// The name of what shows: the page on top, else the session, else the section `item`. The
    /// Board and the chats list everything, and the agent's own session is no page: none.
    @MainActor static func name(page: Page?, session: SessionKey?, item: SidebarItem, in fleet: Fleet) -> String? {
        func project(_ id: String) -> String { fleet.lists.projects.first { $0.id == id }?.name ?? "Project" }
        if let page {
            if case .projectSettings(let id) = page { return "\(project(id)) Settings" }
            return page.title(in: fleet)
        }
        if let session {
            guard !fleet.isPersonalAgent(session) else { return nil }
            return fleet.session(session)?.titled ?? fleet.head(session)?.title ?? fleet.session(session)?.title
        }
        return switch item {
        case .board, .chats: nil
        case .tasks: "Tasks"
        case .skills: "Skills"
        case .hub(let section): section.crumb
        case .integrations: "Integrations"
        case .project(let id): project(id)
        case .bots(let id): fleet.lists.bots.first { $0.id == id }.map(fleet.botName) ?? "Bots"
        }
    }
}

/// The page a message to the agent names, over its composer, with the button that takes it off.
struct AgentPageLabel: View {
    let name: String
    let remove: () -> Void

    var body: some View {
        HStack(spacing: Space.p4) {
            Text("About: \(name)").lineLimit(1).truncationMode(.middle)
            Button(action: remove) {
                Image(systemName: "xmark").font(.system(size: 9, weight: .bold)).hitTarget()
            }
            .buttonStyle(.plain)
            .help("Don’t tell your agent about this page")
            .accessibilityLabel("Take off “\(name)”")
        }
        .font(Theme.meta)
        .foregroundStyle(Theme.secondary)
        .padding(.horizontal, Space.p8)
        .padding(.vertical, Space.p4)
        .surface(radius: Radius.sm)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("agent-page")
    }
}

extension EnvironmentValues {
    /// Set in the agent's chat over a page: its session shows without its own header, inspector
    /// pane or menu bar commands, which stay the page's.
    @Entry var inAgentPanel = false
    /// Set on the page under the agent's open chat, whose composer has the keys then.
    @Entry var underAgentPanel = false
    /// The page a message from the agent's chat can name; `nil` where there is none to add.
    @Entry var agentPage: AgentPage?
    /// Takes images and files for the composer from all of the agent's chat, not its box alone.
    @Entry var composerIntake: ComposerIntake?
}

/// The way into the agent's composer for what is dropped or pasted elsewhere in its chat.
@MainActor final class ComposerIntake {
    /// The composer that takes it now; none while it has none, as with no agent running.
    var composer: UUID?
    var drop: (([NSItemProvider]) -> Bool)?
    #if os(macOS)
    var paste: ((NSPasteboard) -> Bool)?
    #endif
}

#if os(macOS)
/// Behind the agent's chat: ⌘V with an image attaches it also after a click in the transcript,
/// which takes the keyboard from the composer; and a drop on the chat stays out of the page's own
/// composer, which may be under it.
struct ImageCatcher: NSViewRepresentable {
    let intake: ComposerIntake

    func makeNSView(context: Context) -> Catcher { Catcher(intake) }
    func updateNSView(_ view: Catcher, context: Context) {}

    final class Catcher: NSView {
        private let intake: ComposerIntake

        init(_ intake: ComposerIntake) {
            self.intake = intake
            super.init(frame: .zero)
            registerForDraggedTypes([.fileURL, .png, .tiff])
        }

        required init?(coder: NSCoder) { nil }

        override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation { .copy }
        override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool { take(sender.draggingPasteboard) }

        override func performKeyEquivalent(with event: NSEvent) -> Bool {
            let keys = event.modifierFlags.intersection([.command, .shift, .option, .control])
            guard keys == .command, event.charactersIgnoringModifiers == "v", pastes(with: window?.firstResponder),
                  ImageAttachment.available() else { return super.performKeyEquivalent(with: event) }
            return take(.general)
        }

        /// Whether ⌘V is the chat's while `responder` has the keyboard: when nothing has it, or
        /// something in the chat that is no text being written. A terminal or a field of the page's
        /// keeps its own.
        func pastes(with responder: NSResponder?) -> Bool {
            guard let view = responder as? NSView else { return responder == nil || responder === window }
            if (view as? NSText)?.isEditable == true { return false }
            // A view that does not clip is visible past its own bounds, as far as the window goes.
            let shown = view.visibleRect.intersection(view.bounds)
            guard !shown.isEmpty, !view.isHiddenOrHasHiddenAncestor else { return false }
            return bounds.contains(convert(view.convert(NSPoint(x: shown.midX, y: shown.midY), to: nil), from: nil))
        }

        func take(_ board: NSPasteboard) -> Bool { intake.paste?(board) ?? false }
    }
}
#endif

/// The agent's chat over the window: whether it is open, and the page behind it.
struct AgentAccess {
    @Binding var open: Bool
    /// The page the person added to their next message; none unless they do.
    @Binding var added: String?
    /// The page behind the chat; read only where the chat shows, as a session's name comes with
    /// everything else that session streams.
    let page: @MainActor () -> String?
    /// Opens a page from inside the chat, as from its session's cards, once the chat closed.
    var openPage: @MainActor (Page) -> Void = { _ in }
}

/// The agent's mark with the state the person has to act on at its corner.
struct AgentStateMark: View {
    let name: String
    let size: CGFloat
    let state: SessionState?

    var body: some View {
        AgentMark(name: name, size: size)
            .overlay(alignment: .bottomTrailing) {
                if let state {
                    StatusGlyph(state: state, size: size * 0.32)
                        .frame(width: size * 0.5, height: size * 0.5)
                        .background(.ground, in: .circle)
                        .offset(x: size * 0.16, y: size * 0.16)
                }
            }
    }
}

/// The line at the foot of the Mac's and iPad's window: the agent's mark and name, how things
/// stand, and the answers when it asks something simple. A click opens or closes its chat.
// screen: personal-agent-row
struct AgentLineBar: View {
    let fleet: Fleet
    let toggle: () -> Void
    /// Opens the chat, which stays open if it is.
    let open: () -> Void
    @Environment(\.touchLayout) private var touch

    var body: some View {
        if let line = AgentLine.now(fleet) {
            VStack(spacing: 0) {
                Rectangle().fill(Theme.stroke).frame(height: 1)
                HStack(spacing: Space.p8) {
                    Button(action: toggle) {
                        HStack(spacing: Space.p8) {
                            AgentStateMark(name: fleet.agentName, size: 22, state: line.badge)
                            Text(fleet.agentName).font(Theme.title).foregroundStyle(Theme.text).fixedSize()
                            Text(line.text).font(Theme.body).foregroundStyle(line.tone.color)
                                .lineLimit(1).truncationMode(.tail)
                            Spacer(minLength: 0)
                        }
                        .frame(maxHeight: .infinity)
                        .contentShape(.rect)
                    }
                    .buttonStyle(.plain)
                    .help("Open or close the chat with \(fleet.agentName)", shortcut: .agentChat)
                    .accessibilityLabel("\(fleet.agentName), your agent, \(line.text)")
                    .accessibilityIdentifier("agent-line")
                    AgentLineAnswers(fleet: fleet, line: line, open: open)
                    AgentTalkButton(fleet: fleet)
                }
                .padding(.horizontal, Space.p12)
                .frame(height: touch ? 44 : 36)
            }
            .layer(.pane)
        }
    }
}

/// The buttons at the line's end: a simple question's two choices, or one that opens the chat.
private struct AgentLineAnswers: View {
    let fleet: Fleet
    let line: AgentLine
    let open: () -> Void
    /// The request being answered: its buttons go once the machine took the answer.
    @State private var answering: String?

    var body: some View {
        HStack(spacing: Space.p6) {
            switch line.act {
            case .choices(let choices):
                ForEach(Array(choices.enumerated()), id: \.offset) { index, choice in
                    Button(choice) { answer(index) }
                        .buttonStyle(.secondary)
                        .disabled(answering != nil && answering == line.request?.id)
                }
            case .answer: Button("Answer", action: open).buttonStyle(.secondary)
            case .review: Button("Review", action: open).buttonStyle(.secondary)
            case .ask:
                if let ask = line.ask {
                    // The agent's own ask is answered in its chat.
                    AskAnswers(fleet: fleet, ask: ask,
                               open: fleet.isPersonalAgent(fleet.key(of: ask)) ? open : nil, compact: true)
                }
            case nil: EmptyView()
            }
        }
        .controlSize(.small)
        .fixedSize()
    }

    private func answer(_ index: Int) {
        guard let request = line.request else { return }
        answering = request.id
        Task {
            await fleet.answer(request, with: .choice(index: UInt32(index)))
            answering = nil
            // The chat says why it was refused.
            if fleet.refusals[request.session.key] != nil { open() }
        }
    }
}

/// The agent's chat over a page: from the line on the Mac and iPad, a sheet on the iPhone. Its
/// session as anywhere else, under a header of its own; with no agent running, why, and a box
/// that keeps what is written.
// screen: personal-agent-chat
struct AgentPanel: View {
    let fleet: Fleet
    let access: AgentAccess
    var drafts: PromptDrafts = .shared
    /// Whether it is the iPhone's sheet, over everything else.
    var inSheet = false
    /// Moves the chat over its window by its header: so far, and whether it was let go.
    var move: ((CGSize, Bool) -> Void)?
    @GestureState private var moved = CGSize.zero
    @State private var intake = ComposerIntake()
    /// The page behind, followed apart from this view's body: a session's name changes with
    /// everything that session streams.
    @State private var page: String?

    /// The size over a window; a smaller window makes it smaller.
    nonisolated static let size = CGSize(width: 356, height: 580)

    var body: some View {
        let agent = fleet.lists.agent
        VStack(spacing: 0) {
            if let move {
                header(agent)
                    .contentShape(.rect)
                    // By the window's own measure: the header moves under the pointer.
                    .gesture(DragGesture(minimumDistance: 3, coordinateSpace: .global)
                        .updating($moved) { drag, moved, _ in moved = drag.translation }
                        .onEnded { move($0.translation, true) })
                    // Also back to nothing, when the system ends the drag.
                    .onChange(of: moved) { _, moved in move(moved, false) }
            } else {
                header(agent)
            }
            Rectangle().fill(Theme.stroke).frame(height: 1)
            // The oldest ask on the hub's list, while the agent has none of its own.
            if let ask = AgentLine.now(fleet)?.ask, !fleet.isPersonalAgent(fleet.key(of: ask)) {
                AskRow(fleet: fleet, ask: ask) {
                    access.open = false
                    fleet.open(ask)
                }
                .padding(.horizontal, Space.p12)
                Rectangle().fill(Theme.stroke).frame(height: 1)
            }
            if let agent {
                SessionView(fleet: fleet, key: agent.key, drafts: drafts, open: show)
                    .environment(\.inAgentPanel, true)
                    .environment(\.pages, PageNavigator(scope: "agent", open: { page in
                        access.open = false
                        access.openPage(page)
                    }))
                    .environment(\.agentPage, AgentPage(behind: page, added: access.added) { access.added = $0 })
            } else {
                AgentAway(fleet: fleet, drafts: drafts)
            }
        }
        #if os(macOS)
        .background { ImageCatcher(intake: intake) }
        #endif
        .background(.ground)
        .environment(\.composerIntake, intake)
        .onDrop(of: [.fileURL, .image], isTargeted: nil) { intake.drop?($0) ?? false }
        .onChange(observing: access.page, initial: true) { _, shown in page = shown }
        #if os(iOS)
        // Over the composer, which the words go to when they cannot be sent. Where the chat floats
        // over the page, the page's own card shows.
        .overlay(alignment: .bottom) {
            if inSheet { AgentVoiceCard(fleet: fleet) {}.padding(.bottom, Space.p12) }
        }
        #endif
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("agent-chat")
    }

    private func header(_ agent: SessionSummary?) -> some View {
        let state = agent.flatMap { $0.state == .needsYou || $0.state == .error ? $0.state : nil }
        return HStack(spacing: Space.p12) {
            AgentStateMark(name: fleet.agentName, size: 30, state: nil)
            VStack(alignment: .leading, spacing: Space.p2) {
                Text(fleet.agentName).font(Theme.page).foregroundStyle(Theme.text).lineLimit(1)
                    .accessibilityAddTraits(.isHeader)
                // The state in secondary words after its glyph: the attention dot, a failure's
                // red exclamation.
                HStack(spacing: Space.p4) {
                    if let state { StatusGlyph(state: state, size: 7, pulses: false).frame(width: 10, height: 10) }
                    Text(agent.flatMap { agent in state.map { fleet.session(agent.key)?.stateLabel ?? $0.label } }
                        ?? PersonalAgentText.place(state: nil, compact: false))
                        .font(Theme.meta)
                        .foregroundStyle(Theme.secondary)
                        .lineLimit(1)
                }
            }
            Spacer(minLength: 0)
            if let agent {
                HeaderButton(symbol: "arrow.up.left.and.arrow.down.right") { show(agent.key) }
                    .help("Open in full")
                    .accessibilityLabel("Open in full")
            }
            #if os(iOS)
            AgentTalkButton(fleet: fleet)
            #endif
            HeaderButton(symbol: "xmark") { access.open = false }
                .keyboardShortcut(.cancelAction)
                .help("Close", shortcut: .agentChat)
                .accessibilityLabel("Close")
        }
        .padding(.horizontal, Space.p12)
        .padding(.vertical, Space.p8)
    }

    /// Opens a session, the agent's own in full or one of its helpers, in place of the chat.
    private func show(_ key: SessionKey) {
        access.open = false
        AppCommands.shared.send(.openSession(key))
    }
}

/// Where the agent's chat floats over a window: at its bottom right, or where the person moved it,
/// kept as its distance from there, and always whole inside the window.
struct AgentPlace: Equatable {
    var right = 0.0
    var bottom = 0.0

    static let rightKey = "agentChatRight", bottomKey = "agentChatBottom"
    /// Kept free above it: on the Mac the title bar, which the page runs under and where a drag of
    /// the chat's header would move the window.
    #if os(macOS)
    static let top: CGFloat = 40
    #else
    static let top = Space.p12
    #endif

    static func size(in window: CGSize) -> CGSize {
        CGSize(width: max(0, min(AgentPanel.size.width, window.width - 2 * Space.p12)),
               height: max(0, min(AgentPanel.size.height, window.height - Space.p12 - Self.top)))
    }

    /// This place, `moved` so far, as a window of this size has it.
    func shown(in window: CGSize, moved: CGSize = .zero) -> AgentPlace {
        let size = Self.size(in: window)
        return AgentPlace(right: min(max(right - moved.width, 0), max(0, window.width - size.width - 2 * Space.p12)),
                          bottom: min(max(bottom - moved.height, 0), max(0, window.height - size.height - Space.p12 - Self.top)))
    }
}

/// The agent's chat while none runs: why, and a box whose words are in the agent's composer once
/// one does.
private struct AgentAway: View {
    let fleet: Fleet
    let drafts: PromptDrafts
    @State private var kept = PromptDrafts.Content(text: "", images: [])
    /// Which composer of the draft this is; see `PromptDrafts.composer`.
    @State private var id = UUID()

    var body: some View {
        let name = fleet.agentName
        VStack(spacing: Space.p12) {
            Spacer()
            if let line = AgentLine.now(fleet) {
                Text(line.text).font(Theme.body).foregroundStyle(line.tone.color)
            }
            Text("What you write is kept until \(name) runs.").font(Theme.body).foregroundStyle(Theme.secondary)
            Spacer()
            TextField("Message \(name)", text: $kept.text,
                      prompt: Text("Message \(name)").foregroundStyle(Theme.tertiary), axis: .vertical)
                .textFieldStyle(.plain)
                // The reason above it is centred; what is written is not.
                .multilineTextAlignment(.leading)
                .font(Theme.body)
                .foregroundStyle(Theme.text)
                .lineLimit(3...10)
                .padding(Space.p12)
                .surface(fill: Theme.field, border: Theme.strokeStrong)
                .accessibilityIdentifier("agent-kept-words")
        }
        .multilineTextAlignment(.center)
        .padding(Space.p12)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onAppear {
            if let content = drafts.load(PromptDrafts.agentKey) { kept = content }
            drafts.composer(id, of: PromptDrafts.agentKey) { kept.add($0, instead: $1, images: $2) }
        }
        .onDisappear { drafts.composer(id, of: PromptDrafts.agentKey, add: nil) }
        // At once: the agent's own composer reads it as soon as one runs.
        .onChange(of: kept.text) { drafts.save(kept, for: PromptDrafts.agentKey) }
    }
}

/// The line above the iPhone's tabs, where iOS keeps what is always at hand: the agent's mark and
/// how things stand. A tap opens the chat, where every answer is.
struct AgentPill: View {
    let fleet: Fleet
    let open: () -> Void

    var body: some View {
        if let line = AgentLine.now(fleet) {
            HStack(spacing: 0) {
                Button(action: open) {
                    HStack(spacing: Space.p8) {
                        AgentStateMark(name: fleet.agentName, size: 28, state: line.badge)
                        Text(line.text).font(Theme.label).foregroundStyle(line.tone.color)
                            .lineLimit(1).truncationMode(.tail)
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, Space.p12)
                    .frame(maxHeight: .infinity)
                    .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(fleet.agentName), your agent, \(line.text)")
                .accessibilityIdentifier("agent-line")
                #if os(iOS)
                AgentTalkButton(fleet: fleet).padding(.trailing, Space.p8)
                #endif
            }
        }
    }
}

#if os(iOS)
/// Puts the agent's line above the tab bar while there is one to show.
struct AgentAccessory: ViewModifier {
    let fleet: Fleet
    /// Whether a session is open, which has no tabs: the mark in its bar opens the chat there.
    let inSession: Bool
    let open: () -> Void

    func body(content: Content) -> some View {
        let shown = AgentLine.shows(fleet)
        if #available(iOS 26.1, *) {
            content.tabViewBottomAccessory(isEnabled: shown && !inSession) { AgentPill(fleet: fleet, open: open) }
        } else if shown {
            // Without the switch an empty accessory still draws its glass, and one that came and
            // went with the open session would make every tab anew.
            content.tabViewBottomAccessory { AgentPill(fleet: fleet, open: open) }
        } else {
            content
        }
    }
}

/// The agent's mark at the top of a session on the iPhone, where no tabs and so no line show.
struct AgentBarButton: View {
    let fleet: Fleet

    var body: some View {
        if let line = AgentLine.now(fleet) {
            Button { AppCommands.shared.send(.agentChat) } label: {
                AgentStateMark(name: fleet.agentName, size: 26, state: line.badge)
            }
            .accessibilityLabel("\(fleet.agentName), your agent, \(line.text)")
            .accessibilityIdentifier("agent-mark")
        }
    }
}
#endif
