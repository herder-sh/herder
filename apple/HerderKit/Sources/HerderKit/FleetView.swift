import Herder
import SwiftUI

/// The sidebar's entries: `board` is Sessions. Skills has no row of its own; Hub and the Go
/// menu lead to it.
enum SidebarItem: Hashable {
    case board, chats, skills
    /// The Hub area, on one of its sections: the machines, providers and your devices are in it.
    case hub(HubSection)
    /// Tasks: the Basecamp to-dos and Jira issues assigned to you and to the agent.
    case tasks
    /// Integrations: connected services and web artifacts, for owners (`Fleet.showsIntegrations`).
    case integrations
    case project(String)
    /// The bots' conversations: one bot's, by its `BotGroup.id`, or every bot's for `nil`.
    case bots(String?)
}

extension SidebarItem {
    /// Whether `row`'s entry in the sidebar is selected while this shows: Hub's, for every
    /// section of the Hub area.
    func selects(_ row: SidebarItem) -> Bool {
        if case .hub = self, case .hub = row { return true }
        return self == row
    }
}

/// The tab bar's tabs on compact width: the sidebar's sections, Tasks after Sessions as on the
/// Mac, with the projects as one tab, Skills and the Hub area's sections inside Hub, and
/// Integrations for owners.
enum CompactTab: Hashable, CaseIterable {
    case board, tasks, chats, projects, hub, integrations

    /// The tab that shows a sidebar entry.
    init(_ item: SidebarItem) {
        switch item {
        case .project: self = .projects
        case .tasks: self = .tasks
        case .chats, .bots: self = .chats
        case .board: self = .board
        case .skills, .hub: self = .hub
        case .integrations: self = .integrations
        }
    }

    var title: String {
        switch self {
        case .board: "Sessions"
        case .tasks: "Tasks"
        case .chats: "Chats"
        case .projects: "Projects"
        case .hub: "Hub"
        case .integrations: "Integrations"
        }
    }

    /// The tabs `fleet` shows: Integrations only for those who own a machine.
    @MainActor static func shown(_ fleet: Fleet) -> [CompactTab] {
        allCases.filter { $0 != .integrations || fleet.showsIntegrations }
    }

    var symbol: String {
        switch self {
        case .board: Switcher.sessionsSymbol
        case .tasks: TaskWords.symbol
        case .chats: Switcher.chatSymbol
        case .projects: "shippingbox"
        case .hub: Switcher.hubSymbol
        case .integrations: Switcher.integrationsSymbol
        }
    }
}

/// The fleet: tabs on iPhone; herder's own sidebar and panes on iPad and the Mac.
// screen: phone-tabs
struct FleetView: View {
    let fleet: Fleet
    /// Everyone on the machines: Hub lists them, and what needs you there counts on them.
    @State private var people: FleetPeople
    @State private var sheet: AppSheet?
    #if os(macOS)
    /// The window's height, which its sheets keep within.
    @State private var sheetRoom = CGFloat.infinity
    #endif
    @State private var item: SidebarItem = .board
    /// The pages open over the section, on the Mac and iPad.
    @State private var pages = PageStack()
    @State private var session: SessionKey?
    @State private var draft: Draft?
    @State private var tab = CompactTab.board
    @State private var projectsPath: [NavRoute] = []
    @State private var boardPath: [NavRoute] = []
    @State private var tasksPath: [NavRoute] = []
    @State private var chatsPath: [NavRoute] = []
    @State private var hubPath: [NavRoute] = []
    /// The Hub tab's section on iPhone, as the Mac and iPad keep it in `item`.
    @State private var hubSection = HubSection.overview
    @State private var integrationsPath: [NavRoute] = []
    @State private var boardQuery = ""
    /// Whether the chat with the person's agent is open over the page, and the page the person
    /// took off its messages.
    @State private var agentOpen = false
    @State private var agentPageDropped: String?
    /// The session a `herder://session` link asked for, until its machine says whether it has it.
    @State private var linked: SessionKey?
    /// Why a link's session did not open, for the alert that says so.
    @State private var linkProblem: SessionLinkTarget?
    /// Signs with your herder passkey, every change to people and every approval: made once, so
    /// the views that read it do not draw again whenever this view does.
    @State private var signPasskey: PasskeySigner = {
        let authenticator = passkeyAuthenticator()
        return { try await authenticator.sign($0) }
    }()
    /// The request of a device without a passkey on show, and those put off by closing the sheet.
    @State private var actionRequest: ActionRequest?
    @State private var putOff: Set<ActionRequest.ID> = []
    /// Welcome, on a device with no machines, until its new path is done.
    @State private var welcome: WelcomeFlow?
    /// Listens for a new device nearby while herder is in the foreground with machines to share,
    /// and pops its request up (`NearbyPopup`).
    @State private var nearby: NearbyApproval
    @Environment(\.scenePhase) private var scenePhase
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif
    #if os(macOS)
    /// `.inactive` while another app is in front: on the Mac, you are away from herder then.
    @Environment(\.controlActiveState) private var controlActiveState
    #endif
    /// A project's session just closed for not being viewed within `ProjectMemory.window`:
    /// closing it is not viewing it, so it is not remembered as viewed then.
    @State private var closedStale: SessionKey?

    init(fleet: Fleet) {
        self.fleet = fleet
        _welcome = State(initialValue: fleet.machines.isEmpty ? WelcomeFlow() : nil)
        _people = State(initialValue: FleetPeople(fleet: fleet))
        _nearby = State(initialValue: NearbyApproval(transport: MultipeerTransport(.listen, name: MultipeerTransport.deviceName),
                                                     confirm: NearbyApproval.passkey(), share: { try await fleet.shareLink() }))
        #if os(iOS)
        // A tab's badge counts what needs you, in the colour that means it.
        UITabBarItem.appearance().badgeColor = UIColor(Urgency.needsYou.color)
        #endif
    }

    // The body is split in stages: one long modifier chain is more than the type checker
    // finishes in reasonable time.
    var body: some View {
        followingLinks
            .alert(linkProblem.map(\.title) ?? "", isPresented: linkProblemShown, presenting: linkProblem) { problem in
                switch problem {
                case .unpaired:
                    Button("Add machine") { sheet = .addMachine() }
                    Button("Cancel", role: .cancel) {}
                default:
                    Button("OK", role: .cancel) {}
                }
            } message: { problem in
                Text(problem.message)
            }
    }

    private var linkProblemShown: Binding<Bool> {
        Binding(get: { linkProblem != nil }, set: { if !$0 { linkProblem = nil } })
    }

    private var reloading: some View {
        screens
            .environment(\.signPasskey, signPasskey)
            .onOpenURL(perform: open)
            #if os(macOS)
            // A link opens in the one window rather than a new one.
            .handlesExternalEvents(preferring: ["*"], allowing: ["*"])
            #endif
            .onChange(observing: { fleet.machines }) { _, _ in resolveLink() }
            // Who is on each machine, asked again as machines connect and as a sheet closes.
            .task(observing: { fleet.machines.filter { $0.connection == .connected }.map(\.hostId) }) {
                await people.reload(fleet.machines)
            }
            .onChange(of: sheet == nil) { _, closed in
                if closed { Task { await people.reload(fleet.machines) } }
            }
    }

    private var followingLinks: some View {
        reloading
            // A TUI's terminal or secret request comes up as soon as its machine has it, and
            // goes once the machine closes it.
            .onChange(observing: { fleet.actionRequests }, initial: true) { _, requests in
                if let shown = actionRequest, requests.contains(where: { $0.id == shown.id }) { return }
                actionRequest = requests.first { !putOff.contains($0.id) }
            }
            // Closing the sheet puts the request off; the machine still expires it.
            .sheet(item: Binding(get: { actionRequest }, set: { request in
                if request == nil, let shown = actionRequest { putOff.insert(shown.id) }
                actionRequest = request
            })) { request in
                ActionRequestPresenter(fleet: fleet, request: request)
            }
            // A hub this device set up asks to be claimed, as its `herder://own` link would.
            .onChange(of: fleet.claiming) {
                guard let request = fleet.claiming else { return }
                fleet.claiming = nil
                sheet = .approve(request)
            }
            // As a link does: the new session shows once its machine lists it.
            .onChange(of: fleet.revealed) {
                guard let key = fleet.revealed else { return }
                fleet.revealed = nil
                linkProblem = nil
                linked = key
                resolveLink()
            }
            // A machine that never connects leaves the link unanswered; say so rather than wait on.
            .task(id: linked) {
                guard linked != nil else { return }
                try? await Task.sleep(for: .seconds(15))
                if linked != nil {
                    linked = nil
                    linkProblem = .connecting
                }
            }
    }

    private var content: some View {
        Group {
            if let welcome {
                WelcomeView(flow: welcome, fleet: fleet, existing: { sheet = .addMachine(scanning: true) }, finish: { next in
                    self.welcome = nil
                    sheet = next
                })
            } else {
                #if os(iOS)
                if sizeClass == .compact { tabs } else { shell }
                #else
                shell
                #endif
            }
        }
        .tint(Theme.text)
        // A device whose last machine goes welcomes you again; one that gets a machine another
        // way, such as from another device's code, leaves Welcome unless its new path is on.
        .onChange(observing: { fleet.machines.isEmpty }) { _, empty in
            if empty {
                if welcome == nil { welcome = WelcomeFlow() }
            } else if welcome?.yieldsToAMachine == true {
                welcome = nil
            }
        }
        #if os(iOS)
        // An iPad going compact keeps the section it showed, and coming back, Hub's tab's.
        .onChange(of: sizeClass) {
            if sizeClass == .compact {
                tab = CompactTab(item)
                if case .hub(let section) = item { hubSection = section }
            } else if case .hub = item, item != .hub(hubSection) {
                pages.back(to: 0)
                item = .hub(hubSection)
            }
        }
        #endif
    }

    /// Whether this app listens nearby at all (`NearbyApproval.listens`).
    private static let nearbyAllowed = NearbyApproval.listens()

    /// Whether to listen nearby: in the foreground, past Welcome, with a machine that knows
    /// this device as a person, so it has machines to share.
    private var listensNearby: Bool {
        Self.nearbyAllowed && NearbyApproval.foreground(scenePhase) && welcome == nil && fleet.machines.contains { $0.personId != nil }
    }

    /// The nearby card, up on its own unless another sheet is: it waits for that one to close.
    /// Closing it is Not now.
    private var nearbyCard: Binding<Bool> {
        Binding(get: { nearby.popsUp && sheet == nil && actionRequest == nil && !(compact && agentOpen) }, set: { shown in
            if !shown, sheet == nil, actionRequest == nil { nearby.dismiss() }
        })
    }

    #if os(iOS)
    /// Whether a sheet is over the card that shows what is said to the agent.
    private var coversCard: Bool {
        sheet != nil || actionRequest != nil || compact && draft != nil || nearbyCard.wrappedValue
    }
    #endif

    private var presenting: some View {
        content
        .onChange(of: listensNearby, initial: true) { _, listens in nearby.foreground(listens) }
        .sheet(isPresented: nearbyCard) {
            NearbyPopup(approval: nearby)
                #if os(macOS)
                .frame(width: 460, height: 340)
                #else
                .presentationDetents([.medium])
                #endif
        }
        .sheet(item: $sheet) { sheet in
            sheet.view(fleet: fleet) { selection in
                if sheet == .newProject, let projectId = selection.projectId {
                    draft = nil
                    session = nil
                    pages.back(to: 0)
                    item = .project(projectId)
                    tab = .projects
                    projectsPath = [.project(projectId)]
                } else {
                    draft = selection
                }
            } openMachine: { hostId in
                openMachine(hostId)
            } present: { next in
                // A fleet link taken on Add a machine over Welcome signs in in Welcome.
                if case .join(let link) = next, let welcome {
                    self.sheet = nil
                    welcome.signIn(link)
                } else {
                    self.sheet = next
                }
            }
        }
        .environment(\.nearbyApproval, nearby)
        #if os(macOS)
        .environment(\.sheetRoom, sheetRoom)
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { sheetRoom = $0 }
        #endif
        #if os(iOS)
        .fullScreenCover(item: Binding(get: { sizeClass == .compact ? draft : nil }, set: { draft = $0 })) { draft in
            NavigationStack {
                DraftSessionView(fleet: fleet, draft: draft, created: opened) { self.draft = $0 }
                    .id(draft.id)
                    // Closing keeps what is typed, and a session sent from it starts all the same.
                    .toolbar { Button("Close") { self.draft = nil } }
            }
        }
        #endif
    }

    private var commanded: some View {
        presenting
            // The menu bar's and the hotkey's commands; a chat waits for its machine to connect.
            .onChange(observing: { AppCommands.shared.pending }, initial: true) { _, _ in performPending() }
            // Its session opened in full another way, as from a link: two of it would show.
            .onChange(observing: { agentInFull }) { _, full in if full { agentOpen = false } }
            // With the line gone, it would come back by itself with the hub.
            .onChange(observing: { AgentLine.shows(fleet) }) { _, shows in
                if !shows { agentOpen = false }
                // Talk to your agent waits for one, opened cold.
                performPending()
            }
            // A page taken off the agent's messages stays off until another shows, chat open or not.
            .onChange(observing: { agentPageDropped == nil ? nil : agentAccess.page() }) { _, shown in
                if shown != agentPageDropped { agentPageDropped = nil }
            }
            // The iPhone shows one sheet at a time, and what opens under the chat is not seen.
            .onChange(of: sheet != nil || actionRequest != nil || draft != nil) { _, over in if over { leaveAgentSheet() } }
            #if os(iOS)
            // Nor is the card that shows what is being said: that ends there and is kept.
            .onChange(of: coversCard) { _, over in
                guard AgentVoice.shared.fleet === fleet else { return }
                if over { _ = AgentVoice.shared.leaves(.covered) } else { AgentVoice.shared.returns(.covered) }
            }
            #endif
            // What is said to the agent names the page on screen, while herder is in front, unless
            // the person took it off the agent's messages.
            .onChange(observing: { agentAccess.page() == agentPageDropped ? nil : agentAccess.page() }, initial: true) { _, page in
                if AgentVoice.shared.fleet === fleet { AgentVoice.shared.pageBehind = page }
            }
            .onAppear { AppCommands.shared.windows += 1 }
            .onDisappear {
                AppCommands.shared.windows -= 1
                if AgentVoice.shared.fleet === fleet {
                    AgentVoice.shared.pageBehind = nil
                    AgentVoice.shared.returns(.covered)
                }
            }
            .onChange(observing: { fleet.machines.filter { $0.connection == .connected }.map(\.hostId) }) { _, _ in
                performPending()
            }
            .task(observing: { AppCommands.shared.pending }) {
                guard AppCommands.shared.pending != nil, (try? await Task.sleep(for: .seconds(15))) != nil,
                      let command = AppCommands.shared.take() else { return }
                // Still waiting: no machine connected in time.
                let route = CommandRoute(command, fleet: fleet, item: item)
                follow(route != .wait ? route : command == .talkToAgent ? .talk : .problem("No machine is connected to chat on"))
            }
    }

    private var screens: some View {
        remembering
        .onAppear { Launch.mark(.frame) }
        .task { await fleet.follow() }
        .overlay(alignment: .bottom) { ToastView(fleet: fleet) }
        .cheatSheet()
        .alert(fleet.archiveRefusal.map { "Couldn’t archive “\($0.title)”" } ?? "",
               isPresented: Binding(get: { fleet.archiveRefusal != nil }, set: { if !$0 { fleet.archiveRefusal = nil } }),
               presenting: fleet.archiveRefusal) { _ in
            Button("OK", role: .cancel) {}
        } message: { refusal in
            Text(refusal.reason)
        }
        .alert("Rename session", isPresented: Binding(get: { fleet.renaming != nil }, set: { if !$0 { fleet.renaming = nil } })) {
            RenameSessionField(title: fleet.renaming.flatMap { fleet.session($0)?.title } ?? "") { title in
                guard let key = fleet.renaming else { return }
                Task { await fleet.rename(key, to: title) }
            }
            Button("Cancel", role: .cancel) {}
        }
        .onChange(of: draft) {
            // A draft shows in a list's session pane; Machines has none. The Board and Pull
            // Requests keep their list, so starting a session there stays there.
            if let draft {
                session = nil
                if draft.isChat {
                    item = .chats
                    return
                }
                if showsEverySession { return }
                // The list beside the chat is the draft's project, or the Board for a path.
                let shown = draft.projectId.map { id in fleet.lists.projects.contains { $0.id == id } } ?? false
                item = shown ? .project(draft.projectId ?? "") : .board
            }
        }
        .onChange(of: session) { if session != nil { draft = nil } }
        // An archived session closes, wherever it was open.
        .onChange(of: fleet.archiving) { before, _ in
            for key in fleet.archived(since: before) { close(key) }
        }
        // A removed project's pane has nothing left to show.
        .onChange(observing: { fleet.lists.projects.map(\.id) }) { _, ids in
            if case .project(let id) = item, !ids.contains(id) { item = .board }
        }
        // Nor a bot whose conversations are all gone.
        .onChange(observing: { fleet.lists.bots.map(\.id) }) { _, ids in
            if case .bots(let id?) = item, !ids.contains(id) { item = .bots(nil) }
        }
        // A draft belongs to the Board or its own project, a chat to Chats;
        // leaving for elsewhere closes it, and its card stays in those lists.
        .onChange(of: item) { closeDraftAway() }
    }

    private func closeDraftAway() {
        guard let draft else { return }
        let home: SidebarItem = draft.isChat ? .chats : .project(draft.projectId ?? "")
        if item != home && (draft.isChat || !showsEverySession) { self.draft = nil }
    }

    /// The Mac and iPad's section, chosen from the sidebar, the switcher or a command. A project
    /// opens its recent session in the same change that selects it, so its list never shows
    /// alone first.
    private func select(_ next: SidebarItem) {
        if item != next { session = nil }
        item = next
        closeDraftAway()
        reopenLastSession()
    }

    private var selection: Binding<SidebarItem> {
        Binding(get: { item }, set: { select($0) })
    }

    /// The Projects tab's stack on iPhone: entering a project's screen pushes its recent session
    /// over it in the same change, so the screen never shows first and Back lands on its list.
    private var projectsStack: Binding<[NavRoute]> {
        Binding(get: { projectsPath }, set: { next in
            projectsPath = compact ? ProjectMemory.reopening(next, from: projectsPath, last: { lastSession(in: $0) }) : next
        })
    }

    private func lastSession(in projectId: String) -> SessionKey? {
        fleet.lists.projects.first { $0.id == projectId }.flatMap { ProjectMemory.shared.last(in: $0) }
    }

    /// Remembers the session open in a project's pane or pushed from its screen, with when it
    /// was last viewed there: on opening it, and again on leaving it (`ProjectMemory`). Opening it
    /// again on switching to the project is `select`'s and `projectsStack`'s.
    private var remembering: some View {
        commanded
            .onChange(of: PaneShown(item: item, session: session)) { old, new in
                defer { closedStale = nil }
                guard !compact else { return }
                for shown in [old, new] {
                    guard let session = shown.session, session != closedStale, case .project(let id) = shown.item else { continue }
                    remember(session, in: id)
                }
            }
            .onChange(of: projectsPath) { old, new in
                defer { closedStale = nil }
                for path in [old, new] {
                    if let shown = ProjectMemory.shown(in: path), shown.session != closedStale {
                        remember(shown.session, in: shown.projectId)
                    }
                }
            }
            // Leaving the app ends viewing the session open in a project; coming back after the
            // window shows the project's list rather than the session left there.
            #if os(macOS)
            .onChange(of: controlActiveState) { old, new in
                if new == .inactive {
                    rememberShown()
                } else if old == .inactive {
                    closeStaleSession()
                }
            }
            #else
            .onChange(of: scenePhase) { old, new in
                if new == .background { AppCommands.shared.forgetTalk() }
                if new == .active {
                    closeStaleSession()
                } else if old == .active {
                    rememberShown()
                }
            }
            #endif
    }

    /// Remembers the session in view in a project as viewed now, as you leave it for another
    /// app or tab: the Projects tab's on iPhone, while that tab shows; the project pane's on the
    /// Mac and iPad.
    private func rememberShown() {
        if compact {
            if tab == .projects, let shown = ProjectMemory.shown(in: projectsPath) {
                remember(shown.session, in: shown.projectId)
            }
        } else if let session, case .project(let id) = item {
            remember(session, in: id)
        }
    }

    /// On coming back to the app, or to the Projects tab on iPhone: a session open in a project
    /// that was last viewed `ProjectMemory.window` ago or longer closes, in the same change, so
    /// the project's list shows and nothing pops up after it.
    private func closeStaleSession() {
        if compact {
            if let shown = ProjectMemory.shown(in: projectsPath), !viewedRecently(shown.session, in: shown.projectId) {
                closedStale = shown.session
                projectsPath = Array(projectsPath.prefix(1))
            }
        } else if let shown = session, draft == nil, case .project(let id) = item, !viewedRecently(shown, in: id) {
            closedStale = shown
            session = nil
        }
    }

    private func viewedRecently(_ session: SessionKey, in projectId: String) -> Bool {
        guard let project = fleet.lists.projects.first(where: { $0.id == projectId }) else { return false }
        return ProjectMemory.shared.viewedRecently(session, in: project)
    }

    #if os(iOS)
    /// The tab bar's selection on iPhone: leaving Projects ends viewing its session, and coming
    /// back to it after the window shows the project's list, in the change that selects the tab.
    private var tabSelection: Binding<CompactTab> {
        Binding(get: { tab }, set: { next in
            if tab == .projects, next != .projects { rememberShown() }
            let entering = tab != .projects && next == .projects
            tab = next
            if entering { closeStaleSession() }
        })
    }
    #endif

    private func remember(_ session: SessionKey, in projectId: String) {
        guard let project = fleet.lists.projects.first(where: { $0.id == projectId }) else { return }
        ProjectMemory.shared.remember(session, in: project)
    }

    /// On the Mac and iPad, switching to a project with no session chosen opens the one last
    /// viewed in it, if that was recent and it still can.
    private func reopenLastSession() {
        guard !compact, session == nil, draft == nil, case .project(let id) = item else { return }
        session = lastSession(in: id)
    }

    /// Whether the tabs show rather than the sidebar.
    private var compact: Bool {
        #if os(iOS)
        sizeClass == .compact
        #else
        false
        #endif
    }

    /// The Board lists every project's sessions, so a session started from it opens beside it
    /// rather than in its project's pane.
    private var showsEverySession: Bool { item == .board }

    private var shell: some View {
        DesktopShell(fleet: fleet, sheet: $sheet, item: selection, pages: $pages, session: $session, draft: $draft,
                     people: people, opened: opened, perform: perform, agent: agentAccess)
            #if os(iOS)
            .overlay(alignment: .bottom) {
                AgentVoiceCard(fleet: fleet) { perform(.openAgentChat) }.padding(.bottom, 56)
            }
            #endif
    }

    private var agentAccess: AgentAccess {
        AgentAccess(open: $agentOpen, dropped: $agentPageDropped) { [fleet, pages, session, item] in
            #if os(iOS)
            if compact { return compactAgentPage }
            #endif
            return AgentPage.name(page: pages.top, session: session, item: item, in: fleet)
        }
    }

    /// Closes the agent's chat on the iPhone, where it covers what opens; elsewhere it floats
    /// beside it.
    private func leaveAgentSheet() {
        if compact { agentOpen = false }
    }

    /// Whether the agent's session shows in full, where its chat over the page has nothing to add.
    private var agentInFull: Bool {
        #if os(iOS)
        if compact {
            guard case .session(let key)? = path(tab).wrappedValue.last else { return false }
            return fleet.isPersonalAgent(key)
        }
        #endif
        return pages.top == nil && session.map(fleet.isPersonalAgent) == true
    }

    #if os(iOS)
    /// What the tab on show has open, by name: what was pushed last on it, else the tab.
    private var compactAgentPage: String? {
        switch path(tab).wrappedValue.last {
        case .session(let key): AgentPage.name(page: nil, session: key, item: .board, in: fleet)
        case .project(let id): AgentPage.name(page: nil, session: nil, item: .project(id), in: fleet)
        case .page(let page): AgentPage.name(page: page, session: nil, item: .board, in: fleet)
        case nil:
            switch tab {
            case .board, .chats: nil
            case .tasks: "Tasks"
            case .projects: "Projects"
            case .hub: hubSection.crumb
            case .integrations: "Integrations"
            }
        }
    }
    #endif

    /// Carries out the command the menu bar or the hotkey sent, unless it has to wait.
    private func performPending() {
        let commands = AppCommands.shared
        guard let command = commands.pending else { return }
        let route = CommandRoute(command, fleet: fleet, item: item, composing: commands.composing)
        if route == .wait { return }
        _ = commands.take()
        follow(route)
    }

    /// Carries out a command from the window's own controls.
    private func perform(_ command: AppCommand) {
        follow(CommandRoute(command, fleet: fleet, item: item, composing: AppCommands.shared.composing))
    }

    private func follow(_ route: CommandRoute) {
        switch route {
        case .draft(let next, let listens):
            // Over whatever shows, so the draft is in sight: on the Mac a page would cover it.
            sheet = nil
            pages.back(to: 0)
            if next.isChat {
                item = .chats
                tab = .chats
            }
            draft = next
            if listens { AppCommands.shared.listen(for: next.key) }
        case .dictate:
            AppCommands.shared.dictateInComposer()
        case .sheet(let next):
            sheet = next
        case .section(let next):
            leaveAgentSheet()
            pages.back(to: 0)
            select(next)
            tab = CompactTab(next)
            if case .hub(let section) = next {
                hubSection = section
                hubPath = []
            }
            if case .project(let id) = next { projectsStack.wrappedValue = [.project(id)] }
        case .session(let key):
            linkProblem = nil
            linked = key
            resolveLink()
        case .agentChat(let toggles):
            // Asked for outright, as from the capsule, it closes what would cover it.
            if !toggles {
                sheet = nil
                if compact { draft = nil }
            }
            // Under another sheet it would show only once that one closes.
            let covered = sheet != nil || actionRequest != nil || compact && draft != nil
            if agentOpen {
                agentOpen = !toggles
            } else {
                agentOpen = !agentInFull && !covered
            }
        case .talk:
            talk()
        case .reconnect:
            fleet.wake()
        case .wait:
            break
        case .problem(let text):
            fleet.toast = Toast(text: text, failed: true)
        }
    }

    /// Listens for the agent, with nothing over the card that shows it.
    private func talk() {
        let voice = AgentVoice.shared
        guard voice.state != .listening else { return }
        // The key that talks also ends a composer's dictation, whose words are then in its draft.
        if AppCommands.shared.stopDictating() || Dictation.isActive { return }
        guard welcome == nil, voice.fleet === fleet else {
            fleet.toast = Toast(text: "Your agent needs a hub.", failed: true)
            return
        }
        #if os(iOS)
        sheet = nil
        if compact { draft = nil }
        if let shown = actionRequest {
            putOff.insert(shown.id)
            actionRequest = nil
        }
        // Those of the views below too, but not the agent's chat, which has a card of its own.
        for case let scene as UIWindowScene in UIApplication.shared.connectedScenes {
            var under = scene.keyWindow?.rootViewController
            if compact, agentOpen { under = under?.presentedViewController }
            if let under, under.presentedViewController != nil { under.dismiss(animated: true) }
        }
        #endif
        voice.start()
    }

    /// Shows a session just created from a draft: beside the Board or Chats it
    /// was started from, in its project's pane, or pushed on the Projects or Chats tab it was
    /// started from, else on the Board.
    private func opened(_ key: SessionKey) {
        draft = nil
        pages.back(to: 0)
        if !showsEverySession, let projectId = fleet.lists.projects.first(where: { $0.sessions.contains { $0.key == key } })?.projectId {
            item = .project(projectId)
        }
        session = key
        if tab == .projects {
            projectsPath.append(.session(key))
        } else if tab == .chats {
            chatsPath.append(.session(key))
        } else {
            tab = .board
            boardPath = [.session(key)]
        }
    }

    /// Opens what a `herder://` link names; one herder cannot read says so.
    private func open(_ url: URL) {
        // An earlier link's alert would keep this one's sheet from showing.
        linkProblem = nil
        switch AppLink(url: url) {
        case .session(let key):
            linked = key
            resolveLink()
        case .approve(let request):
            if case .addMachine? = sheet, request.kind == .machine {
                fleet.openedClaim = request
            } else {
                sheet = .approve(request)
            }
        case .join(let link):
            // Welcome signs in itself rather than under a sheet.
            if let welcome { welcome.signIn(link) } else { sheet = .join(link) }
        case .invite(let link):
            sheet = .acceptInvite(link)
        case nil:
            fleet.toast = Toast(text: "herder cannot open that link", failed: true)
        }
    }

    /// Shows a machine's page under the Hub area's Machines: over that section on the Mac and
    /// iPad, pushed on the Hub tab on iPhone.
    private func openMachine(_ hostId: HostId) {
        #if os(iOS)
        if sizeClass == .compact {
            leaveAgentSheet()
            tab = .hub
            hubSection = .machines
            hubPath = [.page(.machine(hostId))]
            return
        }
        #endif
        pages.back(to: 0)
        select(.hub(.machines))
        pages.open(.machine(hostId))
    }

    /// Opens the linked session once its machine lists it, or says why it cannot.
    private func resolveLink() {
        guard let key = linked else { return }
        let target = SessionLinkTarget(key, machines: fleet.machines)
        if target == .connecting { return }
        linked = nil
        if target == .open {
            show(key)
        } else {
            linkProblem = target
        }
    }

    /// Brings a session forward: selected beside the Board, Chats for a chat, or Bots for a bot's,
    /// on the Mac and iPad; pushed on the Board tab on iPhone.
    private func show(_ key: SessionKey) {
        leaveAgentSheet()
        sheet = nil
        draft = nil
        pages.back(to: 0)
        let chat = fleet.machines.first { $0.hostId == key.hostId }?.sessions.first { $0.sessionId == key.sessionId }?.chat
        let bot = fleet.lists.bots.contains { $0.sessions.contains { $0.key == key } }
        item = bot ? .bots(nil) : chat == true ? .chats : .board
        session = key
        tab = .board
        boardPath = [.session(key)]
    }

    /// Closes a session's pane, and pops it and what was pushed over it on every tab.
    private func close(_ key: SessionKey) {
        if session == key { session = nil }
        for path in [$projectsPath, $boardPath, $tasksPath, $chatsPath, $hubPath, $integrationsPath] {
            if let index = path.wrappedValue.firstIndex(of: .session(key)) { path.wrappedValue.removeSubrange(index...) }
        }
    }

    #if os(iOS)
    private var tabs: some View {
        TabView(selection: tabSelection) {
            ForEach(CompactTab.shown(fleet), id: \.self) { tab in
                self.tab(tab)
                    .tabItem { Label(tab.title, systemImage: tab.symbol) }
                    .modifier(TabBadge(fleet: fleet, people: people, tab: tab))
                    .tag(tab)
                    // A page pushes onto the tab it opens from.
                    .environment(\.pages, PageNavigator(scope: "tab.\(tab)",
                                                         open: { path(tab).wrappedValue.append(.page($0)) },
                                                         close: { _ = path(tab).wrappedValue.popLast() }))
            }
        }
        .modifier(AgentAccessory(fleet: fleet, inSession: inSession) { agentOpen = true })
        // Above the tabs and the line over them.
        .overlay(alignment: .bottom) {
            if !agentOpen { AgentVoiceCard(fleet: fleet) { agentOpen = !agentInFull }.padding(.bottom, 116) }
        }
        .sheet(isPresented: $agentOpen) {
            AgentPanel(fleet: fleet, access: compactAgentAccess, inSheet: true)
                .presentationDetents([.large])
                .layer(.sheet)
                .presentationBackground(Theme.sheet)
        }
    }

    /// The agent's access, its pages opening on the tab on show.
    private var compactAgentAccess: AgentAccess {
        var access = agentAccess
        access.openPage = { path(tab).wrappedValue.append(.page($0)) }
        return access
    }

    /// Whether the tab on show has a session open, which hides the tab bar.
    private var inSession: Bool {
        if case .session? = path(tab).wrappedValue.last { true } else { false }
    }

    private func path(_ tab: CompactTab) -> Binding<[NavRoute]> {
        switch tab {
        case .board: $boardPath
        case .tasks: $tasksPath
        case .chats: $chatsPath
        case .projects: $projectsPath
        case .hub: $hubPath
        case .integrations: $integrationsPath
        }
    }

    @ViewBuilder private func tab(_ tab: CompactTab) -> some View {
        switch tab {
        case .projects:
            NavigationStack(path: projectsStack) {
                ProjectsTab(fleet: fleet)
                    .toolbar {
                        ActivityToolbarButton(fleet: fleet) { sheet = .activity }
                        Button("Add project", systemImage: "plus") { sheet = .newProject }
                    }
                    .navigationDestination(for: NavRoute.self, destination: destination)
            }
            .environment(\.sessionPath, projectsStack)
        case .chats:
            NavigationStack(path: $chatsPath) {
                ChatsView(fleet: fleet, draft: $draft)
                    .toolbar {
                        ActivityToolbarButton(fleet: fleet) { sheet = .activity }
                        BoardSortMenu(BoardSort.sessions, key: BoardSort.sessionsKey)
                        NewChatButton(fleet: fleet, draft: $draft)
                    }
                    .navigationDestination(for: NavRoute.self, destination: destination)
            }
            .environment(\.sessionPath, $chatsPath)
        case .board:
            NavigationStack(path: $boardPath) {
                BoardView(fleet: fleet, draft: $draft, query: boardQuery)
                    .alwaysSearchable(text: $boardQuery, prompt: "Tasks")
                    // Only while open work waits on an offline machine.
                    .safeAreaInset(edge: .bottom, spacing: 0) {
                        BoardStalledWork(fleet: fleet) { hostId in
                            if let hostId {
                                openMachine(hostId)
                            } else {
                                hubSection = .machines
                                hubPath = []
                                self.tab = .hub
                            }
                        }
                    }
                    .toolbar {
                        ActivityToolbarButton(fleet: fleet) { sheet = .activity }
                        BoardSortMenu()
                        Button("New session", systemImage: "plus") { sheet = .newSession }
                    }
                    .navigationDestination(for: NavRoute.self, destination: destination)
            }
            .environment(\.sessionPath, $boardPath)
        case .tasks:
            NavigationStack(path: $tasksPath) {
                TasksView(fleet: fleet)
                    .toolbar { ActivityToolbarButton(fleet: fleet) { sheet = .activity } }
                    .navigationDestination(for: NavRoute.self, destination: destination)
            }
            .environment(\.sessionPath, $tasksPath)
        case .hub:
            NavigationStack(path: $hubPath) {
                HubArea(fleet: fleet, people: people, sheet: $sheet, section: $hubSection)
                    .navigationDestination(for: NavRoute.self, destination: destination)
            }
            .environment(\.sessionPath, $hubPath)
        case .integrations:
            NavigationStack(path: $integrationsPath) {
                IntegrationsView(fleet: fleet, sheet: $sheet)
                    .navigationDestination(for: NavRoute.self, destination: destination)
            }
            .environment(\.sessionPath, $integrationsPath)
        }
    }

    @ViewBuilder private func destination(_ route: NavRoute) -> some View {
        switch route {
        case .session(let key): SessionView(fleet: fleet, key: key)
        case .project(let id): ProjectView(fleet: fleet, id: id, draft: $draft)
        case .page(let page): page.view(fleet: fleet, sheet: $sheet)
        }
    }
    #endif
}

/// "2 of 3 machines connected".
struct ConnectionLine: View {
    let machines: [MachineSummary]

    static func text(_ machines: [MachineSummary]) -> String {
        let connected = machines.filter(\.connected).count
        if machines.isEmpty { return "" }
        if connected < machines.count { return "\(connected) of \(machines.count) machines connected" }
        return machines.count == 1 ? "1 machine connected" : "All \(machines.count) machines connected"
    }

    /// Only while a machine is not connected: all being well needs no line.
    var body: some View {
        if machines.contains(where: { !$0.connected }) {
            // Colour on the glyph alone; the words stay neutral.
            HStack(spacing: Space.p6) {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Theme.attention)
                Text(Self.text(machines)).foregroundStyle(Theme.secondary)
            }
            .font(Theme.meta.weight(.medium))
            .padding(.vertical, Space.p4)
        }
    }
}

/// The projects as compact rows, most recently active first, each opening its own screen, where
/// a session starts. A search keeps the projects whose name or path matches,
/// and those with sessions that match, listing those sessions under it.
struct ProjectsView: View {
    let fleet: Fleet
    let projects: [ProjectGroup]
    @State private var query = ""
    @Environment(\.sessionPath) private var path

    private var searching: Bool { !query.trimmingCharacters(in: .whitespaces).isEmpty }

    var body: some View {
        let shown = ProjectGroup.found(projects, query: query)
        List {
            ForEach(shown) { project in
                projectRow(project)
                    .listRowBackground(Theme.card)
                if searching {
                    ForEach(project.sessions) { row($0) }
                }
            }
        }
        .environment(\.defaultMinListRowHeight, 36)
        .overlay {
            if projects.isEmpty {
                EmptyState(symbol: "square.stack.3d.up", title: "No sessions yet",
                           message: "Sessions on your machines show here, by project.")
            } else if shown.isEmpty {
                ContentUnavailableView.search(text: query)
            }
        }
        .alwaysSearchable(text: $query, prompt: "Projects and sessions")
        .scrollContentBackground(.hidden)
        .background(.ground)
        .refreshable { fleet.wake() }
        .navigationTitle("Projects")
    }

    /// A row that opens the project's screen by setting the tab's whole path, so the stack takes
    /// the project with its recent session over it (`ProjectMemory.reopening`) in one change. A
    /// NavigationLink pushes the project alone first, so its list showed before the session.
    @ViewBuilder private func projectRow(_ project: ProjectGroup) -> some View {
        if let path {
            Button { path.wrappedValue = [.project(project.id)] } label: {
                HStack(spacing: Space.p8) {
                    header(project)
                    Image(systemName: "chevron.forward")
                        .font(Theme.caption.weight(.semibold))
                        .foregroundStyle(Theme.tertiary)
                        .accessibilityHidden(true)
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
        } else {
            NavigationLink(value: NavRoute.project(project.id)) { header(project) }
        }
    }

    /// A project's one compact row: its icon and name, its live status, and how long since
    /// anything happened in it.
    private func header(_ project: ProjectGroup) -> some View {
        HStack(spacing: Space.p12) {
            ProjectIcon(projectId: project.projectId, name: project.name, image: fleet.projectIcon(project.projectId),
                        size: 28)
            VStack(alignment: .leading, spacing: Space.p2) {
                Text(project.name).font(Theme.title).foregroundStyle(Theme.text).lineLimit(1)
                Text(ProjectSessions.status(live: project.live, archived: project.archived))
                    .font(Theme.meta).foregroundStyle(Theme.tertiary).lineLimit(1)
            }
            Spacer(minLength: Space.p4)
            if !project.age.isEmpty {
                Text(project.age).font(Theme.meta).foregroundStyle(Theme.tertiary)
            }
        }
        .padding(.vertical, Space.p4)
        .contentShape(.rect)
    }

    private func row(_ session: SessionSummary) -> some View {
        NavigationLink(value: NavRoute.session(session.key)) {
            SessionRow(session: session, showsProject: false)
        }
        .listRowBackground(Theme.card)
        .padding(.leading, Space.p24)
    }
}

/// A project's own screen on iPhone, as the project's pane on iPad: its sessions, with starting
/// one and the project's settings at hand.
struct ProjectView: View {
    let fleet: Fleet
    let id: String
    @Binding var draft: Draft?
    @Environment(\.pages) private var pages
    @State private var query = ""

    var body: some View {
        let project = fleet.lists.projects.first { $0.id == id }
        Group {
            if let project {
                ProjectSessions(fleet: fleet, live: project.live, archived: project.archived, query: query,
                                drafting: (draft: $draft, shows: { $0.projectId == id }))
            }
        }
        .alwaysSearchable(text: $query, prompt: "Sessions")
        .background(.ground)
        .refreshable { fleet.wake() }
        .pollsTasks(fleet)
        .navigationTitle(project?.name ?? "Project")
        .toolbar {
            BoardSortMenu(BoardSort.sessions, key: BoardSort.sessionsKey)
            if let projectId = project?.projectId {
                ProjectTaskCount(fleet: fleet, projectId: projectId)
                Button("Project settings", systemImage: "gearshape") { pages.open(.projectSettings(projectId: id)) }
                Button("New session", systemImage: "plus") { draft = Draft.inProject(projectId, fleet: fleet) }
                    .disabled(Draft.inProject(projectId, fleet: fleet) == nil)
            }
        }
    }
}

/// The chats on iPhone: their sessions, pushed when tapped; "Bots" switches to the bots'
/// conversations, kept apart from yours, with the bots' settings in its toolbar.
struct ChatsView: View {
    enum Shown: Hashable { case mine, bots }

    let fleet: Fleet
    @Binding var draft: Draft?
    @State private var query = ""
    @State private var shown = Shown.mine

    var body: some View {
        let lists = fleet.lists
        let empty = lists.chats.isEmpty && lists.archivedChats.isEmpty && DraftRows.isEmpty(in: fleet, shows: \.isChat)
        VStack(spacing: 0) {
            Picker("Chats", selection: $shown) {
                Text("Mine").tag(Shown.mine)
                Text(lists.botsWaiting > 0 ? "Bots · \(lists.botsWaiting)" : "Bots").tag(Shown.bots)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding(.horizontal, Theme.margin)
            .padding(.vertical, Space.p8)
            Group {
                switch shown {
                case .bots:
                    BotSessions(fleet: fleet, groups: lists.bots, query: query)
                // With no chats it says so, rather than the list's "No sessions yet".
                case .mine where empty:
                    EmptyState(symbol: Switcher.chatSymbol, title: "No chats yet",
                               message: "A chat is a session about no project: ask anything.")
                case .mine:
                    ProjectSessions(fleet: fleet, live: lists.chats, archived: lists.archivedChats, query: query,
                                    drafting: (draft: $draft, shows: { $0.isChat }))
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .alwaysSearchable(text: $query, prompt: shown == .mine ? "Chats" : "Bot conversations")
        .background(.ground)
        .refreshable { fleet.wake() }
        .navigationTitle("Chats")
    }
}

/// The field of the rename alert, starting from the session's current title.
private struct RenameSessionField: View {
    let title: String
    let rename: (String) -> Void
    @State private var typed = ""

    var body: some View {
        TextField("Title", text: $typed)
            .onAppear { typed = title }
        Button("Rename") {
            let trimmed = typed.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty && trimmed != title { rename(trimmed) }
        }
    }
}

extension View {
    /// A search field kept in sight under the title on iPhone, where a scrolled list would hide
    /// it until pulled down, so it goes unnoticed.
    func alwaysSearchable(text: Binding<String>, prompt: LocalizedStringKey) -> some View {
        #if os(iOS)
        searchable(text: text, placement: .navigationBarDrawer(displayMode: .always), prompt: prompt)
        #else
        searchable(text: text, prompt: prompt)
        #endif
    }
}

#if os(iOS)
/// The Projects tab's list, which follows the projects on its own: read in the tab view, every
/// change to the lists would draw the whole app again.
private struct ProjectsTab: View {
    let fleet: Fleet

    var body: some View {
        ProjectsView(fleet: fleet, projects: fleet.lists.projects)
    }
}

/// Chats' New Chat, on a connected machine.
private struct NewChatButton: View {
    let fleet: Fleet
    @Binding var draft: Draft?

    var body: some View {
        Button("New chat", systemImage: "plus") { draft = Draft.chat(fleet: fleet) }
            .disabled(Draft.chat(fleet: fleet) == nil)
    }
}

/// A tab's badge: on Sessions, how many requests wait for you; on Hub, how many things
/// there need you.
private struct TabBadge: ViewModifier {
    let fleet: Fleet
    let people: FleetPeople
    let tab: CompactTab

    func body(content: Content) -> some View {
        let count = switch tab {
        case .board: fleet.lists.requests.count
        case .hub: HubProblem.found(fleet: fleet, directory: people.directory(fleet.machines)).needingYou.count
        case .tasks: FleetTasks.shared.needsYou(hubs: fleet.knownTaskHubs.map(\.hostId))
        case .chats, .projects, .integrations: 0
        }
        return content.badge(count)
    }
}
#endif

extension View {
    /// `onChange(of:)` on what `value` reads, which only this modifier follows: a view whose body
    /// read it would be drawn again on every change to the fleet, and all it holds with it.
    func onChange<Value: Equatable>(observing value: @escaping @MainActor () -> Value, initial: Bool = false,
                                    _ action: @escaping (Value, Value) -> Void) -> some View {
        modifier(ObservedChange(value: value, initial: initial, action: action))
    }

    /// `task(id:)` on what `id` reads, followed as `onChange(observing:)` follows its value.
    func task<ID: Equatable>(observing id: @escaping @MainActor () -> ID,
                             _ action: @escaping @MainActor @Sendable () async -> Void) -> some View {
        modifier(ObservedTask(id: id, action: action))
    }
}

private struct ObservedChange<Value: Equatable>: ViewModifier {
    let value: @MainActor () -> Value
    let initial: Bool
    let action: (Value, Value) -> Void

    func body(content: Content) -> some View {
        content.onChange(of: value(), initial: initial, action)
    }
}

private struct ObservedTask<ID: Equatable>: ViewModifier {
    let id: @MainActor () -> ID
    let action: @MainActor @Sendable () async -> Void

    func body(content: Content) -> some View {
        content.task(id: id(), action)
    }
}

/// What the Mac and iPad's panes show: the section and the session open beside it.
private struct PaneShown: Equatable {
    let item: SidebarItem
    let session: SessionKey?
}
