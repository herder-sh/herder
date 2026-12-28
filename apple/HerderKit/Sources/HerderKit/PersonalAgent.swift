import Herder
import SwiftUI

/// The signed-in person's personal agent (`docs/specs/personal-agent.md`): pinned at the top of
/// the Board and the chats under its name, its hidden helpers as cards in its transcript that
/// open and promote, on a hub's page the agent's name, and the Personal agent integration's page
/// (`PersonalAgentPage`): on or off, and for owners the hub's default name and agent prompt.
///
/// The agent's session is the newest live one a machine lists as the person's agent
/// (`Lists.agent`). Its name and why none runs come from the hub, with `get_personal_agent`:
/// asked when the hub connects, whenever the listed agent session changes, and when its
/// settings open.
enum PersonalAgentText {
    /// The name to save from what was typed: `nil`, the hub's default, for an empty one.
    static func name(_ typed: String) -> String? {
        let trimmed = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    /// The pinned row's second line: why no agent runs, else what it is about, else what it is
    /// doing.
    static func line(agent: SessionSummary?, waiting: String?) -> String {
        guard let agent else { return waiting.map { "Waiting: \($0)" } ?? "Starting…" }
        if let summary = agent.summary, !summary.isEmpty { return summary }
        return agent.activity
    }

    /// What the agent's session is called everywhere: the `name` the hub says, else the title its
    /// machine lists, which newer machines keep as the agent's name. Never the title written
    /// from its conversation.
    static func title(name: String?, head: SessionHead?) -> String {
        [name, head?.title].lazy.compactMap { $0 }.first { !$0.isEmpty } ?? "Your agent"
    }

    /// The state the pinned row's mark carries: only one the person has to act on. That the
    /// agent works on its own is no news.
    static func attention(_ state: SessionState) -> SessionState? {
        state == .needsYou || state == .error ? state : nil
    }

    /// The header's small line after its `state`, if it says one: whose agent it is and where
    /// it works. On a phone the state takes the place of "Your agent".
    static func place(state: String?, compact: Bool) -> String {
        state != nil && compact ? "All machines" : "Your agent · All machines"
    }
}

extension SessionModel {
    /// The state the person's agent's header says, given its queue: none at rest.
    func agentState(_ queue: [QueuedPrompt], activity: Bool) -> SessionState? {
        let state = headerState(queue, activity: activity)
        return state == .idle || state == .done ? nil : state
    }
}

/// The personal agent's own mark: the first letter of its name on the accent.
struct AgentMark: View {
    let name: String
    let size: CGFloat

    static func initial(_ name: String) -> String {
        (name.first(where: \.isLetter) ?? name.first).map { $0.uppercased() } ?? "A"
    }

    var body: some View {
        Circle().fill(Theme.accent)
            .frame(width: size, height: size)
            .overlay {
                Text(Self.initial(name))
                    .font(.system(size: size * 0.48, weight: .bold))
                    .foregroundStyle(Theme.onAccent)
            }
            .accessibilityHidden(true)
    }
}

extension Fleet {
    /// The connected hub the person's agent lives on: a hub that knows this device as a person.
    var agentHub: HostId? {
        machines.first { !$0.hosts.isEmpty && $0.personId != nil && $0.connection == .connected }?.hostId
    }

    /// Whether `key` is the person's agent's session, as listed or through another copy.
    func isPersonalAgent(_ key: SessionKey) -> Bool {
        guard let agent = lists.agent?.key else { return false }
        return agent == key || agent == listed(key)
    }

    /// What the person's agent is called; see `PersonalAgentText.title`.
    var agentName: String {
        lists.agent?.title ?? PersonalAgentText.title(name: personalAgent?.name, head: nil)
    }

    /// Whether `key`'s chat names the machine it runs on and offers another: not the person's
    /// agent's, which works on all of them, and which the hub places. The inspector names it.
    func namesMachine(of key: SessionKey) -> Bool { !isPersonalAgent(key) }

    /// How a machine lists `key`'s session now.
    func head(_ key: SessionKey) -> SessionHead? {
        liveMachines.first { $0.hostId == key.hostId }?.sessions.first { $0.sessionId == key.sessionId }
    }

    /// Asks the hub for the person's agent when the hub connects and whenever the listed agent
    /// session or its title changes, as a rename on another device changes it; forgets it while
    /// no hub is connected.
    func askPersonalAgent() {
        guard let hub = agentHub else {
            personalAgentAsked = nil
            if personalAgent != nil { personalAgent = nil }
            return
        }
        // The title its machine lists: the agent's own in the lists is the hub's name for it.
        let title = lists.agent.flatMap { head($0.key)?.title } ?? ""
        let asked = "\(hub) \(lists.agent?.key.sessionId ?? "") \(title)"
        guard asked != personalAgentAsked else { return }
        personalAgentAsked = asked
        Task { try? await changePersonalAgent(.getPersonalAgent) }
    }

    /// Sends a personal agent command to the hub, keeping the agent it answers with.
    func changePersonalAgent(_ command: CommandBody) async throws {
        guard let hub = agentHub else { throw HerderError.Local(detail: "No hub is connected") }
        guard case .personalAgent(let agent) = try await client.send(hostId: hub, command: command) else {
            throw HerderError.Local(detail: "The hub did not answer with the agent")
        }
        personalAgent = agent
    }
}

/// The person's agent, pinned at the top of the Board and the chats: its name, and what it is
/// about or why none runs. A tap opens its session.
// screen: personal-agent-row
struct PersonalAgentRow: View {
    let fleet: Fleet
    let selection: Binding<SessionKey?>?
    @Environment(\.sessionPath) private var path

    /// Whether there is one to pin: an agent session a machine lists, connected or not, so the
    /// row keeps its place while its hub is away; or the hub's word on why none runs. In a
    /// search, one whose name it finds.
    @MainActor static func shows(_ fleet: Fleet, query: String = "") -> Bool {
        let query = query.trimmingCharacters(in: .whitespaces)
        return (fleet.lists.agent != nil || fleet.personalAgent?.waiting != nil)
            && (query.isEmpty || fleet.agentName.localizedStandardContains(query))
    }

    var body: some View {
        let agent = fleet.lists.agent
        let name = fleet.agentName
        let attention = agent.flatMap { PersonalAgentText.attention($0.state) }
        let state = attention.map { state in agent.flatMap { fleet.session($0.key)?.stateLabel } ?? state.label }
        let line = PersonalAgentText.line(agent: agent, waiting: fleet.personalAgent?.waiting)
        let content = HStack(alignment: .top, spacing: 10) {
            AgentMark(name: name, size: 32)
                .overlay(alignment: .bottomTrailing) {
                    if let attention, let state {
                        StatusGlyph(state: attention, size: 9)
                            .frame(width: 16, height: 16)
                            .background(.ground, in: .circle)
                            .offset(x: 5, y: 5)
                            .accessibilityLabel(state)
                    }
                }
            VStack(alignment: .leading, spacing: 3) {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(name).font(Theme.title).foregroundStyle(Theme.text).lineLimit(1)
                    Spacer(minLength: 8)
                    Text("Your agent").font(Theme.meta).foregroundStyle(Theme.tertiary)
                }
                Text(line)
                    .font(Theme.body)
                    .foregroundStyle(agent == nil ? Theme.attention : Theme.tertiary)
                    .lineLimit(2)
            }
        }
        .padding(.vertical, 8)
        .padding(.horizontal, 10)
        .overlay {
            RoundedRectangle(cornerRadius: Radius.lg).strokeBorder(Theme.accent.opacity(0.38), lineWidth: 1)
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("personal-agent")
        if let agent {
            SessionButton(key: agent.key, open: sessionOpener(selection: selection, path: path)) { content }
                // The list drew its chevron outside the row's border; the tasks' rows have none.
                .navigationLinkIndicatorVisibility(.hidden)
                .accessibilityLabel([name, "your agent", state, line].compactMap { $0 }.joined(separator: ", "))
        } else {
            content
        }
    }
}

/// A helper of the person's agent, a card where the agent started it: its title, state and
/// summary, Open, and Promote, which makes it a session of its own in the session list.
// screen: helper-card
struct HelperCard: View {
    let child: ChildRef
    let fleet: Fleet
    let parent: SessionKey
    let open: ((SessionKey) -> Void)?
    @State private var promoting = false

    var body: some View {
        let key = fleet.child(child.sessionId, of: parent)
        let session = fleet.session(key)
        let progress = session?.progress ?? .idle
        let summary = fleet.head(key)?.summary
        // Promoted, it has no parent and is listed as a session of its own.
        let promoted = session != nil && session?.parent == nil
        VStack(alignment: .leading, spacing: Space.p8) {
            HStack(alignment: .firstTextBaseline, spacing: Space.p8) {
                Text(session?.title ?? child.task)
                    .font(Theme.title).foregroundStyle(Theme.text).lineLimit(2)
                Spacer(minLength: Space.p8)
                Text("Helper").font(Theme.meta).foregroundStyle(Theme.tertiary)
                Text(progress.label).font(Theme.meta).foregroundStyle(progress.color)
            }
            if let summary, !summary.isEmpty {
                Text(summary).font(Theme.body).foregroundStyle(Theme.secondary).lineLimit(3)
            }
            HStack(spacing: Space.p8) {
                if let open {
                    Button("Open") { open(key) }.buttonStyle(.secondary)
                } else {
                    NavigationLink("Open", value: NavRoute.session(key)).buttonStyle(.secondary)
                }
                if promoted {
                    Text("Promoted to a session of its own").font(Theme.meta).foregroundStyle(Theme.tertiary)
                } else {
                    Button("Promote") {
                        promoting = true
                        Task {
                            await fleet.send(.promoteSession(sessionId: key.sessionId), about: key)
                            promoting = false
                        }
                    }
                    .buttonStyle(.primary)
                    .disabled(promoting)
                    .help("Make it a session of its own, in the session list")
                }
            }
        }
        .padding(Space.p12)
        .surface()
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("helper-card")
    }
}

/// The person's own agent, on its hub's page: its name, blank for the hub's default. What every
/// agent on the hub shares is on the Personal agent integration's page (`PersonalAgentPage`).
// screen: personal-agent-settings
struct PersonalAgentSection: View {
    let fleet: Fleet
    @State private var name = ""
    @State private var error: String?

    var body: some View {
        let agent = fleet.personalAgent
        VStack(alignment: .leading, spacing: Space.p8) {
            SettingsList(title: "Personal agent", caption: "Your agent runs your work in herder.") {
                SettingRow(label: "Your agent's name", hint: "Blank goes back to the hub's default") {
                    TextField(agent?.defaultName ?? "Collie", text: $name)
                        .textFieldStyle(.plain)
                        .font(Theme.body)
                        .foregroundStyle(Theme.text)
                        .autocorrectionDisabled()
                        .onSubmit { save(.setPersonalAgentName(name: PersonalAgentText.name(name))) }
                        .padding(.horizontal, Space.p8)
                        .frame(maxWidth: 240, minHeight: ControlHeight.md)
                        .surface(radius: Radius.sm, fill: Theme.field, border: Theme.strokeStrong)
                        .accessibilityIdentifier("personal-agent-name")
                }
            }
            if let error {
                Text(error).font(Theme.meta).foregroundStyle(Theme.failure)
            }
        }
        .accessibilityIdentifier("personal-agent-settings")
        .task {
            try? await fleet.changePersonalAgent(.getPersonalAgent)
        }
        .onChange(of: agent, initial: true) { _, agent in
            guard let agent else { return }
            name = agent.named ? agent.name : ""
        }
    }

    private func save(_ command: CommandBody) {
        Task {
            do {
                try await fleet.changePersonalAgent(command)
                error = nil
            } catch {
                self.error = describe(error)
            }
        }
    }
}

extension IntegrationStatus {
    /// The Personal agent's, on the hub the person's agent lives on (`Fleet.agentHub`): "On",
    /// "On · waiting" while none runs, "Off", or "Needs a hub" with none. Empty while the hub
    /// has not said.
    static func personalAgent(hub: Machine?, agent: PersonalAgent?) -> IntegrationStatus {
        guard hub != nil else { return IntegrationStatus(text: "Needs a hub") }
        guard let agent else { return IntegrationStatus(text: "") }
        guard agent.enabled else { return IntegrationStatus(text: "Off", setUp: true) }
        if agent.waiting != nil { return IntegrationStatus(text: "On · waiting", tone: .warning) }
        return IntegrationStatus(text: "On", tone: .success)
    }
}

extension Fleet {
    /// The connected hub the person's agent lives on, as a machine.
    var agentHubMachine: Machine? {
        agentHub.flatMap { hub in machines.first { $0.hostId == hub } }
    }
}

/// The Personal agent integration, opened from Integrations, on the hub the person's agent
/// lives on: on or off, which owners switch; why no agent runs, when the hub says; for owners
/// the default name and agent prompt every agent on the hub gets; and the hub's machines
/// marked 24/7, where agents run, each opening its page. Off by default.
// screen: personal-agent-integration
struct PersonalAgentPage: View {
    let fleet: Fleet
    @State private var alwaysOn: AlwaysOnMachines
    @State private var refusal: String?
    @State private var turning = false

    init(fleet: Fleet) {
        self.init(fleet: fleet, alwaysOn: AlwaysOnMachines(fleet: fleet))
    }

    /// The page with `alwaysOn` asking the machines, for tests.
    init(fleet: Fleet, alwaysOn: AlwaysOnMachines) {
        self.fleet = fleet
        _alwaysOn = State(initialValue: alwaysOn)
    }

    static let about = "Each person on the hub gets one chat, their personal agent, pinned at the top of their sessions. It starts and follows their work in herder, and answers them in Slack and Telegram."
    static let machinesCaption = "Agents run on the hub owners’ machines marked 24/7 that have their person on them."

    var body: some View {
        let hub = fleet.agentHubMachine
        let owner = hub?.role == .owner
        let agent = fleet.personalAgent
        DetailPage(title: "Personal agent", status: hub.map { "on \($0.name)" } ?? "") {
            if let hub {
                VStack(alignment: .leading, spacing: Space.p24) {
                    VStack(alignment: .leading, spacing: Space.p8) {
                        Text(Self.about).font(Theme.body).foregroundStyle(Theme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                        SettingsGroup {
                            SettingRow(label: "Personal agent",
                                       hint: owner ? "Off by default" : "Only the hub’s owners turn it on or off") {
                                if agent == nil {
                                    ProgressView().controlSize(.small)
                                } else {
                                    Toggle("Personal agent", isOn: Binding(get: { agent?.enabled ?? false },
                                                                           set: { turn($0) }))
                                        .labelsHidden().toggleStyle(.settings)
                                        .disabled(!owner || turning)
                                }
                            }
                            .accessibilityIdentifier("personal-agent-enabled")
                        }
                    }
                    if let refusal { Callout(.danger, title: "The hub refused", message: refusal) }
                    if let waiting = agent?.waiting {
                        Callout(.warning, title: "Waiting", message: waiting)
                            .accessibilityIdentifier("personal-agent-waiting")
                    }
                    if owner {
                        PersonalAgentDefaults(fleet: fleet)
                    }
                    AlwaysOnSection(fleet: fleet, hub: hub, caption: Self.machinesCaption, machines: alwaysOn)
                }
            } else {
                EmptyState(symbol: "person.crop.circle", title: "Needs a hub",
                           message: "The personal agent lives on a hub that knows you as a person. Connect to one first.")
            }
        }
        .task(id: fleet.agentHub) {
            try? await fleet.changePersonalAgent(.getPersonalAgent)
        }
    }

    /// Turns it on or off on the hub; a refusal shows on the page.
    private func turn(_ on: Bool) {
        turning = true
        Task {
            do {
                try await fleet.changePersonalAgent(.setPersonalAgentEnabled(enabled: on))
                refusal = nil
            } catch {
                refusal = describe(error)
            }
            turning = false
        }
    }
}

/// What every personal agent on the hub gets, for its owners: the default name and the agent
/// prompt, saved together.
struct PersonalAgentDefaults: View {
    let fleet: Fleet
    @State private var defaultName = ""
    @State private var prompt = ""
    @State private var error: String?

    var body: some View {
        let agent = fleet.personalAgent
        VStack(alignment: .leading, spacing: Space.p8) {
            SettingsList(title: "Every agent on this hub", caption: "Only owners change these. Each person can rename their own agent on the hub’s page.") {
                SettingRow(label: "Default name") {
                    TextField("Collie", text: $defaultName)
                        .textFieldStyle(.plain)
                        .font(Theme.body)
                        .foregroundStyle(Theme.text)
                        .autocorrectionDisabled()
                        .padding(.horizontal, Space.p8)
                        .frame(maxWidth: 240, minHeight: ControlHeight.md)
                        .surface(radius: Radius.sm, fill: Theme.field, border: Theme.strokeStrong)
                        .accessibilityIdentifier("personal-agent-default-name")
                }
                RowDivider()
                VStack(alignment: .leading, spacing: Space.p8) {
                    Text("Agent prompt").font(Theme.label).foregroundStyle(Theme.text)
                    TextEditor(text: $prompt)
                        .font(Theme.body)
                        .scrollContentBackground(.hidden)
                        .frame(minHeight: 120)
                        .padding(Space.p4)
                        .surface(radius: Radius.sm, fill: Theme.field, border: Theme.strokeStrong)
                        .accessibilityIdentifier("personal-agent-prompt")
                    HStack {
                        Spacer()
                        Button("Save") { save() }
                            .buttonStyle(.primary)
                            .accessibilityIdentifier("personal-agent-save")
                    }
                }
                .padding(Theme.cellPadding)
            }
            if let error {
                Text(error).font(Theme.meta).foregroundStyle(Theme.failure)
            }
        }
        .onChange(of: agent, initial: true) { _, agent in
            guard let agent else { return }
            defaultName = agent.defaultName
            prompt = agent.prompt
        }
    }

    private func save() {
        Task {
            do {
                try await fleet.changePersonalAgent(.setPersonalAgentDefaults(defaultName: defaultName, prompt: prompt))
                error = nil
            } catch {
                self.error = describe(error)
            }
        }
    }
}
