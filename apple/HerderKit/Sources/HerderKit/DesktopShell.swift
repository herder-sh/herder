import Herder
import SwiftUI

/// iPad and the Mac: herder's own sidebar and panes, edge to edge, with no system chrome
/// around them. Sessions, Chats, Bots and projects show their sessions beside the open one;
/// the other sections fill the width. An object opens as a page over the section, under a back button
/// to it.
// screen: shell
struct DesktopShell: View {
    let fleet: Fleet
    @Binding var sheet: AppSheet?
    @Binding var item: SidebarItem
    @Binding var pages: PageStack
    @Binding var session: SessionKey?
    @Binding var draft: Draft?
    /// Everyone on the machines, for Hub and what needs you there.
    let people: FleetPeople
    let opened: (SessionKey) -> Void
    /// Carries out a command, as the menu bar does.
    let perform: (AppCommand) -> Void
    /// The person's agent's chat over the window, opened from the line at its foot.
    var agent: AgentAccess?
    var drafts: PromptDrafts = .shared
    @AppStorage("sidebarCollapsed") private var sidebarCollapsed = true
    /// Read here too, so the Tasks header's counts follow the board's View menu.
    @AppStorage(TaskBoardView.unlinkedKey) private var showsUnlinkedTasks = false
    @AppStorage(ProjectOrder.sortKey) private var projectSort = ProjectSort.manual
    @AppStorage(ProjectOrder.manualKey) private var projectOrder = ""
    /// The sidebar's search, which every list of sessions filters by.
    @State private var query = ""
    /// Puts the keyboard in the sidebar's search once it shows, as the rail's search asks.
    @State private var searching = false
    /// The open draft's prompt as typed, for its card.
    @State private var typed = TypedPrompt()
    /// Where the person moved the agent's chat, and how far they have it now.
    @AppStorage(AgentPlace.rightKey) private var agentRight = 0.0
    @AppStorage(AgentPlace.bottomKey) private var agentBottom = 0.0
    @State private var agentMoved = CGSize.zero

    var body: some View {
        VStack(spacing: 0) {
            panes
                .environment(\.underAgentPanel, showsAgentChat)
                .overlay { agentChat }
                // Closed while it is dragged, it opens again where it was kept.
                .onChange(of: showsAgentChat) { agentMoved = .zero }
            if agent != nil {
                AgentLineBar(fleet: fleet, toggle: { perform(.agentChat) }, open: {
                    if agent?.open == false { perform(.agentChat) }
                })
            }
        }
        .background(Theme.canvas)
        #if os(macOS)
        .ignoresSafeArea(.container, edges: .top)
        #endif
    }

    /// The agent's chat, at the window's bottom right until the person moves it by its header; no
    /// larger than the window.
    @ViewBuilder private var agentChat: some View {
        if let agent = openedAgent, showsAgentChat {
            GeometryReader { window in
                let size = AgentPlace.size(in: window.size)
                let kept = AgentPlace(right: agentRight, bottom: agentBottom)
                let place = kept.shown(in: window.size).shown(in: window.size, moved: agentMoved)
                AgentPanel(fleet: fleet, access: agent, drafts: drafts, move: { moved, ended in
                    agentMoved = ended ? .zero : moved
                    guard ended else { return }
                    // From where it showed: a smaller window may have it elsewhere than it was kept.
                    let place = kept.shown(in: window.size).shown(in: window.size, moved: moved)
                    (agentRight, agentBottom) = (place.right, place.bottom)
                })
                .clipShape(.rect(cornerRadius: Radius.xl))
                .overlay(RoundedRectangle(cornerRadius: Radius.xl).strokeBorder(Theme.strokeStrong))
                .floating()
                .frame(width: size.width, height: size.height)
                .padding(.trailing, place.right + Space.p12)
                .padding(.bottom, place.bottom + Space.p12)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
            }
        }
    }

    private var showsAgentChat: Bool { agent?.open == true && AgentLine.shows(fleet) }

    /// The agent's access, its pages opening over this window's.
    private var openedAgent: AgentAccess? {
        var access = agent
        access?.openPage = open
        return access
    }

    private var panes: some View {
        HStack(spacing: 0) {
            Group {
                if sidebarCollapsed {
                    SidebarRail(fleet: fleet, item: section, session: $session,
                                collapsed: $sidebarCollapsed, order: order) {
                        searching = true
                        sidebarCollapsed = false
                    }
                    .frame(width: 76)
                } else {
                    Sidebar(fleet: fleet, item: section, session: $session, sheet: $sheet, query: $query,
                            searching: $searching, collapsed: $sidebarCollapsed, sort: $projectSort,
                            manual: $projectOrder)
                        .frame(width: 220)
                }
            }
            .layer(.pane)
            Rectangle().fill(Theme.stroke).frame(width: 1)
            Group {
                if let page = pages.top {
                    VStack(spacing: 0) {
                        PageTrail(crumbs: crumbs) { pages.back(to: $0) }
                            .overlay(alignment: .trailing) { ActivityChip(fleet: fleet).padding(.trailing, Theme.margin) }
                        page.view(fleet: fleet, sheet: $sheet).id(page)
                    }
                } else {
                    content
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .environment(\.pages, PageNavigator(scope: "desktop", open: open, close: { pages.close() }))
        #if os(macOS)
        // As AppKit's own lists do: a page that fits the window stays put rather than stretch
        // under a swipe, each frame of which redraws the whole pane.
        .scrollBounceBehavior(.basedOnSize)
        #endif
    }

    /// Opens `page`; a page of the Hub area's (`HubSection.home`) opens under its section, as
    /// the web app's does. Opened from outside Hub, it leaves where it was opened: its Back
    /// lands on the section that lists it.
    private func open(_ page: Page) {
        let shown = Self.item(opening: page, over: item, pages: pages)
        if shown != item {
            if case .hub = item {} else {
                pages.back(to: 0)
                session = nil
            }
            item = shown
        }
        pages.open(page)
    }

    /// The section shown once `page` opens over `item` with `pages` open. Inside Hub, only a
    /// page opened from the section itself moves; one opened over another page stays over it.
    static func item(opening page: Page, over item: SidebarItem, pages: PageStack) -> SidebarItem {
        guard let home = HubSection.home(of: page) else { return item }
        if case .hub = item, pages.top != nil { return item }
        return .hub(home)
    }

    /// The sidebar's selection: choosing a section, even the one shown, closes its pages.
    private var section: Binding<SidebarItem> {
        Binding(get: { item }, set: { next in
            pages.back(to: 0)
            item = next
        })
    }

    /// The section, then each page open over it, for the page's back button and name.
    private var crumbs: [String] {
        let lists = fleet.lists
        let root = switch item {
        case .board: "Sessions"
        case .tasks: "Tasks"
        case .chats: "Chats"
        case .skills: "Skills"
        case .hub(let section): section.crumb
        case .integrations: "Integrations"
        case .project(let id): lists.projects.first { $0.id == id }?.name ?? "Project"
        case .bots(let id): lists.bots.first { $0.id == id }.map(fleet.botName) ?? "Bots"
        }
        return [root] + pages.pages.map { page in
            // A project's settings opened from elsewhere say whose they are.
            if case .projectSettings(let id) = page, item != .project(id) {
                return "\(lists.projects.first { $0.id == id }?.name ?? "Project") Settings"
            }
            return page.title(in: fleet)
        }
    }

    @ViewBuilder private var content: some View {
        let lists = fleet.lists
        switch item {
        case .project(let id):
            let project = lists.projects.first { $0.id == id }
            ListAndSession(fleet: fleet, drafts: drafts, session: $session, draft: $draft, typed: $typed,
                           opened: opened, start: ("New session", { perform(.newSession) })) {
                Pane(fleet: fleet, title: project?.name ?? "Project",
                     status: project.map { ProjectSessions.status(live: $0.live, archived: $0.archived) } ?? "",
                     shortStatus: project.map { ProjectSessions.shortStatus(live: $0.live, archived: $0.archived) },
                     state: project?.state, icon: ProjectIcon(projectId: project?.projectId, name: project?.name, image: fleet.projectIcon(project?.projectId), size: 30),
                     switcher: switcher) {
                    drafting({ $0.projectId == id }) {
                        if let project {
                            ProjectSessions(fleet: fleet, live: project.live, archived: project.archived,
                                            query: query, projectId: project.projectId, selection: $session)
                        }
                    }
                } actions: {
                    if let projectId = project?.projectId {
                        ProjectTaskCount(fleet: fleet, projectId: projectId, inHeader: true)
                    }
                    BoardSortMenu(BoardSort.sessions, key: BoardSort.sessionsKey, inHeader: true)
                    PaneButton(title: "New session", symbol: "plus", prominent: true) { draft = Draft.inProject(id, fleet: fleet) }
                    HeaderButton(symbol: "gearshape") { pages.open(.projectSettings(projectId: id)) }
                        .help("Project settings")
                        .accessibilityLabel("Project settings")
                }
            }
            .pollsTasks(fleet)
        case .chats:
            ListAndSession(fleet: fleet, drafts: drafts, session: $session, draft: $draft, typed: $typed,
                           opened: opened, start: ("New chat", { perform(.newSession) })) {
                Pane(fleet: fleet, title: "Chats",
                     status: ProjectSessions.status(live: lists.chats, archived: lists.archivedChats, noun: .chat),
                     shortStatus: ProjectSessions.shortStatus(live: lists.chats, archived: lists.archivedChats, noun: .chat),
                     switcher: switcher) {
                    drafting(\.isChat) {
                        ProjectSessions(fleet: fleet, live: lists.chats, archived: lists.archivedChats,
                                        query: query, selection: $session, chats: true)
                    }
                } actions: {
                    BoardSortMenu(BoardSort.sessions, key: BoardSort.sessionsKey, inHeader: true)
                    PaneButton(title: "New chat", symbol: "plus", prominent: true) { draft = Draft.chat(fleet: fleet) }
                        .disabled(Draft.chat(fleet: fleet) == nil)
                }
            }
        case .bots(let id):
            let groups = lists.bots(id)
            ListAndSession(fleet: fleet, drafts: drafts, session: $session, draft: $draft, typed: $typed,
                           opened: opened, start: nil) {
                Pane(fleet: fleet, title: id == nil ? "Bots" : groups.first.map(fleet.botName) ?? "Bots",
                     status: BotSessions.status(groups), switcher: switcher) {
                    BotSessions(fleet: fleet, groups: groups, query: query, selection: $session)
                } actions: {
                    // One bot's opens its own page; the bots' settings are in Integrations.
                    if let group = groups.first, id != nil {
                        HeaderButton(symbol: "gearshape") { pages.open(.bot(hostId: group.hostId, botId: group.botId)) }
                            .help("Bot settings")
                            .accessibilityLabel("Bot settings")
                    }
                    PaneButton(title: "Add bot", symbol: "plus", prominent: true) { sheet = .addBot(.slack) }
                        .disabled(fleet.botMachines.isEmpty)
                }
            }
        case .board:
            ListAndSession(fleet: fleet, drafts: drafts, session: $session, draft: $draft, typed: $typed,
                           opened: opened, start: ("New session", { perform(.newSession) })) {
                Pane(fleet: fleet, title: "Sessions", status: boardStatus(lists), switcher: switcher) {
                    drafting { BoardView(fleet: fleet, selection: $session, query: query) }
                } actions: {
                    BoardSortMenu(inHeader: true)
                    PaneButton(title: "New session", symbol: "plus", prominent: true) { sheet = .newSession }
                }
            }
        case .tasks:
            Pane(fleet: fleet, title: "Tasks", status: TasksView.status(fleet, showsUnlinked: showsUnlinkedTasks), switcher: switcher,
                 note: TasksView.offlineNote(fleet)) {
                TasksView(fleet: fleet, noteInHeader: true)
            } actions: {
                EmptyView()
            }
        case .skills:
            Pane(fleet: fleet, title: "Skills", status: SkillLibrary(fleet.machines).status, switcher: switcher) {
                SkillsView(fleet: fleet, sheet: $sheet, session: session)
            } actions: {
                SkillActions(fleet: fleet, sheet: $sheet)
            }
        case .hub(let shown):
            HubPane(fleet: fleet, people: people, sheet: $sheet,
                    section: Binding(get: { shown }, set: { item = .hub($0) }), switcher: switcher)
        case .integrations:
            // Only owners list it; anywhere else it draws nothing, whatever selected it.
            if fleet.showsIntegrations {
                // Just its name: each row says how its integration stands.
                Pane(fleet: fleet, title: "Integrations", switcher: switcher) {
                    IntegrationsView(fleet: fleet, sheet: $sheet)
                } actions: {
                    EmptyView()
                }
            }
        }
    }

    /// A list under the rows of the sessions being written (`DraftRows`), so they show among the
    /// rest until started or dropped: each that `shows`, by default every one but a chat.
    private func drafting<List: View>(
        _ shows: @escaping (Draft) -> Bool = { !$0.isChat }, @ViewBuilder _ list: () -> List
    ) -> some View {
        VStack(spacing: 0) {
            DraftRows(fleet: fleet, draft: $draft, typed: typed, drafts: drafts, query: query, shows: shows)
            list()
        }
    }

    private var order: ProjectOrder { ProjectOrder(sort: projectSort, stored: projectOrder) }

    private var switcher: Switcher { Switcher(fleet: fleet, item: section, session: $session, order: order) }

    /// How many tasks are open and how many of them work. The machines say their own state
    /// above the list, so the line keeps one shape and is never cut.
    private func boardStatus(_ lists: ShownLists) -> String {
        let tasks = lists.board()
        let working = tasks.filter { $0.state == .working }.count
        // "0 working" says nothing; the count shows only while something works.
        return working > 0 ? "\(tasks.count) open · \(working) working" : "\(tasks.count) open"
    }
}

/// A list pane beside the open session; where that is too narrow, the open session takes
/// the list's place, with a way back.
private struct ListAndSession<List: View>: View {
    let fleet: Fleet
    let drafts: PromptDrafts
    @Binding var session: SessionKey?
    @Binding var draft: Draft?
    @Binding var typed: TypedPrompt
    let opened: (SessionKey) -> Void
    /// What starts one from the empty detail, as ⌘N does: "New chat" in Chats; `nil` where
    /// none starts here, as in Bots, whose sessions start from Slack or Telegram.
    let start: (title: String, action: () -> Void)?
    @ViewBuilder var list: List
    @AppStorage("listHidden") private var listHidden = false
    /// The session the list moved on to after archiving the open one: it opens with the keyboard
    /// left on the list, for E to archive it in turn.
    @State private var movedOn: SessionKey?

    var body: some View {
        // One tree at every width: the list and the session stay where they are in it, and the
        // width only sizes or hides them. A list in a branch that flips with the width was torn
        // down as a zoom or full screen took the window across it, mid live resize, and SwiftUI
        // asserted as the dying list laid out its rows again: the app crashed.
        GeometryReader { geometry in
            let wide = geometry.size.width >= 820
            let open = session != nil || draft != nil
            // Narrow, the open session takes the list's place: the list stays, out of sight.
            let covered = !wide && open
            HStack(spacing: 0) {
                if !listHidden || !open {
                    list.frame(width: wide ? 380 : covered ? 0 : nil)
                        .layer(wide ? .pane : .canvas)
                        .environment(\.pageMargin, Theme.paneMargin)
                        .environment(\.openNextTask, openNext)
                        .opacity(covered ? 0 : 1)
                        // Out of reach too: no clicks, and no J, K or E from the keyboard.
                        .disabled(covered)
                        .accessibilityHidden(covered)
                    if wide { Rectangle().fill(Theme.stroke).frame(width: 1) }
                }
                if wide || open {
                    VStack(alignment: .leading, spacing: 0) {
                        if !wide {
                            Button { session = nil; draft = nil } label: {
                                Label("Back", systemImage: "chevron.left")
                            }
                            .buttonStyle(.ghost)
                            .padding(.horizontal, Space.p8)
                            .padding(.vertical, Space.p4)
                        }
                        detail
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
        .onChange(of: session) { _, key in
            if key != movedOn { movedOn = nil }
        }
    }

    private func openNext(_ key: SessionKey?) {
        movedOn = key
        session = key
    }

    @ViewBuilder private var detail: some View {
        if let draft {
            DraftSessionView(fleet: fleet, draft: draft, created: opened, moved: { self.draft = $0 }, typed: $typed,
                             drafts: drafts)
                .id(draft.id)
        } else if let session {
            SessionView(fleet: fleet, key: session, drafts: drafts) { self.session = $0 }
                .environment(\.focusesPrompt, session != movedOn)
        } else {
            EmptyState(symbol: "text.bubble", title: "No session open", message: "Pick one from the list.") {
                if let start {
                    Button(start.title, systemImage: "plus", action: start.action)
                        .buttonStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }
}

/// A pane: its `PageHeader` with the Activity chip, then the content. Its search is the
/// sidebar's.
struct Pane<Content: View, Actions: View>: View {
    /// For the Activity chip, before the page's actions.
    let fleet: Fleet
    let title: String
    /// The page's live status sentence (`PageHeader.status`).
    var status = ""
    /// The status shortened for a narrow pane (`PageHeader.shortStatus`).
    var shortStatus: String?
    /// A project's rolled-up state, before the status.
    var state: SessionState?
    /// A project's tile before the title.
    var icon: ProjectIcon?
    /// Makes the title a menu of the app's sections and projects.
    var switcher: Switcher?
    /// A quiet aside after the status (`PageHeader.note`).
    var note: HeaderNote?
    @ViewBuilder var content: Content
    @ViewBuilder var actions: Actions

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            PageHeader(title: title, status: status, shortStatus: shortStatus, state: state, icon: icon,
                       switcher: switcher, note: note) {
                ActivityChip(fleet: fleet)
                actions
            }
            content
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

/// The sections and projects, for a pane title's menu, so the sidebar can stay collapsed.
struct Switcher {
    /// The symbol of Sessions.
    static let sessionsSymbol = "text.bubble"
    /// The symbol of Machines.
    static let machinesSymbol = "desktopcomputer"
    /// The symbol of Providers.
    static let providersSymbol = "person.2"
    /// The symbol of Chats, wherever it is listed.
    static let chatSymbol = "bubble.left"
    /// The symbol of Bots.
    static let botsSymbol = "bubble.left.and.bubble.right"
    /// The symbol of Hub, the hub card's mark.
    static let hubSymbol = "point.3.filled.connected.trianglepath.dotted"
    /// The symbol of Integrations.
    static let integrationsSymbol = "puzzlepiece.extension"
    let fleet: Fleet
    let item: Binding<SidebarItem>
    let session: Binding<SessionKey?>
    /// The projects' order, the sidebar's.
    let order: ProjectOrder

    @MainActor @ViewBuilder var items: some View {
        Button("Sessions", systemImage: Self.sessionsSymbol) { go(.board) }
        Button("Tasks", systemImage: TaskWords.symbol) { go(.tasks) }
        Button("Hub", systemImage: Self.hubSymbol) { go(.hub(.overview)) }
        if fleet.showsIntegrations {
            Button("Integrations", systemImage: Self.integrationsSymbol) { go(.integrations) }
        }
        Button("Bots", systemImage: Self.botsSymbol) { go(.bots(nil)) }
        Divider()
        Button("Chats", systemImage: Self.chatSymbol) { go(.chats) }
        ForEach(order.sorted(fleet.lists.projects)) { project in
            Button(project.name, systemImage: "shippingbox") { go(.project(project.id)) }
        }
    }

    @MainActor private func go(_ next: SidebarItem) {
        if !item.wrappedValue.selects(next) { session.wrappedValue = nil }
        item.wrappedValue = next
    }
}

/// The sidebar, as the Mac's own: the search, the sections, then Chats and the projects in
/// the order the user chose; at its foot, only while open work waits on an offline machine, a
/// line that says so, and on the Mac, Settings.
// screen: sidebar
struct Sidebar: View {
    #if os(macOS)
    static let topBar = Theme.headerHeight
    #else
    static let topBar: CGFloat = 44
    #endif
    /// The sidebar's grid: a row's icon `inset` from the row's edge in a column `icon` wide, its
    /// label `gap` after it; a heading starts where the icons do.
    static let inset = Space.p8
    static let icon: CGFloat = 18
    static let gap = Space.p8
    /// A section's row: where it goes, its title and its symbol.
    struct Entry {
        let item: SidebarItem
        let title: String
        let symbol: String
    }

    /// The sections, in order, Tasks after Sessions; Integrations after Hub for those who own a
    /// machine. The machines, providers and your devices are in Hub's area.
    @MainActor static func sections(_ fleet: Fleet) -> [Entry] {
        var sections = [
            Entry(item: .board, title: "Sessions", symbol: Switcher.sessionsSymbol),
            Entry(item: .tasks, title: "Tasks", symbol: TaskWords.symbol),
            Entry(item: .hub(.overview), title: "Hub", symbol: Switcher.hubSymbol),
            Entry(item: .bots(nil), title: "Bots", symbol: Switcher.botsSymbol),
        ]
        if fleet.showsIntegrations {
            sections.insert(Entry(item: .integrations, title: "Integrations", symbol: Switcher.integrationsSymbol), at: 3)
        }
        return sections
    }
    let fleet: Fleet
    @Binding var item: SidebarItem
    @Binding var session: SessionKey?
    @Binding var sheet: AppSheet?
    /// What the lists of sessions are filtered by.
    @Binding var query: String
    /// Asks for the keyboard in the search; set back once it has it.
    @Binding var searching: Bool
    @Binding var collapsed: Bool
    @Binding var sort: ProjectSort
    /// The manual order, as `ProjectOrder` keeps it.
    @Binding var manual: String
    @State private var showsQuiet = false
    @FocusState private var searchFocused: Bool
    @Environment(\.pages) private var pages
    #if os(macOS)
    @Environment(\.openSettings) private var openSettings
    #endif

    private func select(_ next: SidebarItem) {
        if item != next { session = nil }
        item = next
    }

    /// Hub's Machines, with the machine's page over it when the line names one.
    private func openMachine(_ hostId: HostId?) {
        select(.hub(.machines))
        if let hostId { pages.open(.machine(hostId)) }
    }

    var body: some View {
        let lists = fleet.lists
        let (shown, quiet) = ProjectOrder(sort: sort, stored: manual).folded(lists.projects, open: item)
        VStack(alignment: .leading, spacing: Space.p2) {
            // The collapse toggle alone: New Session is each list's own button and ⌘N, Reconnect
            // the menu bar's ⌘R and a list's pull to refresh.
            HStack {
                Spacer()
                IconButton(symbol: "sidebar.left", help: "Collapse the sidebar", shortcut: .sidebar) { collapsed = true }
            }
            // Room for the window's traffic lights on the Mac.
            .frame(height: Self.topBar)
            .padding(.horizontal, Space.p4)

            search
                .padding(.bottom, Space.p12)

            ForEach(Self.sections(fleet), id: \.title) { section in
                SidebarRow(title: section.title, symbol: section.symbol, selected: item.selects(section.item),
                           badge: section.item == .tasks ? TasksView.needsYou(fleet) : 0) {
                    select(section.item)
                }
            }
            // Each bot filters Bots to its own conversations.
            ForEach(lists.bots) { group in
                SidebarRow(title: fleet.botName(group), symbol: "", selected: item == .bots(group.id),
                           indented: true) { select(.bots(group.id)) }
            }

            heading("Projects") {
                Menu {
                    Picker("Sort projects", selection: $sort) {
                        ForEach(ProjectSort.allCases, id: \.self) { Text($0.label).tag($0) }
                    }
                    .pickerStyle(.inline)
                } label: {
                    Image(systemName: "arrow.up.arrow.down")
                }
                .buttonStyle(IconButtonStyle())
                .menuStyle(.button).menuIndicator(.hidden).fixedSize()
                .help("Sort projects")
                .accessibilityLabel("Sort projects")
                IconButton(symbol: "plus", help: "Add project") { sheet = .newProject }
            }
            .controlSize(.small)
            ScrollView {
                VStack(spacing: Space.p2) {
                    // The sessions about no project, first among the places sessions live.
                    SidebarRow(title: "Chats", symbol: Switcher.chatSymbol, selected: item == .chats) { select(.chats) }
                    ForEach(shown) { project in row(project, among: shown + quiet) }
                    if !quiet.isEmpty {
                        Button { withAnimation(Motion.standard) { showsQuiet.toggle() } } label: {
                            HStack(spacing: Self.gap) {
                                Image(systemName: "chevron.right")
                                    .font(Theme.caption)
                                    .rotationEffect(.degrees(showsQuiet ? 90 : 0))
                                    .frame(width: Self.icon)
                                Text(showsQuiet ? "Hide quiet projects" : "\(quiet.count) quiet")
                                Spacer()
                            }
                            .font(Theme.body)
                            .foregroundStyle(Theme.tertiary)
                            .padding(.horizontal, Self.inset)
                            .frame(height: SidebarRow.height)
                            .contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                        .help("Projects with nothing done in them for 30 days")
                        if showsQuiet {
                            ForEach(quiet) { project in row(project, among: shown + quiet) }
                        }
                    }
                }
            }
            .scrollIndicators(.never)
            Spacer(minLength: 0)
            StalledWork(machines: lists.machines, open: openMachine)
            #if os(macOS)
            SidebarRow(title: "Settings", symbol: "gearshape", selected: false) { openSettings() }
                .padding(.top, Space.p8)
            #endif
        }
        .padding(.horizontal, Space.p8)
        .padding(.bottom, Space.p12)
        .frame(maxHeight: .infinity, alignment: .top)
        .onChange(of: searching, initial: true) { _, asked in
            guard asked else { return }
            searchFocused = true
            searching = false
        }
    }

    /// The search, as the Mac's sidebar has it: what it finds shows in Sessions unless a list of
    /// sessions is open.
    private var search: some View {
        HStack(spacing: Space.p6) {
            Image(systemName: "magnifyingglass").foregroundStyle(Theme.tertiary)
            // The prompt in the tertiary colour, so it never reads as typed text.
            TextField("Search", text: $query, prompt: Text("Search").foregroundStyle(Theme.tertiary))
                .textFieldStyle(.plain)
                .foregroundStyle(Theme.text)
                .focused($searchFocused)
                .onChange(of: query) { _, typed in
                    switch item {
                    case .board, .chats, .project, .bots: break
                    default: if !typed.isEmpty { select(.board) }
                    }
                }
            if !query.isEmpty {
                Button { query = "" } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(Theme.tertiary).hitOutset()
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear search")
            }
        }
        .font(Theme.body)
        .padding(.horizontal, Self.inset)
        .frame(height: ControlHeight.md)
        .background(Theme.raised.opacity(0.6), in: .rect(cornerRadius: Radius.sm))
    }

    private func heading<Actions: View>(
        _ title: String, @ViewBuilder actions: () -> Actions = { EmptyView() }
    ) -> some View {
        HStack(spacing: Space.p2) {
            SectionHeading(title: title)
            Spacer()
            actions()
        }
        .frame(minHeight: ControlHeight.sm)
        .padding(.leading, Self.inset)
        .padding(.trailing, Space.p4)
        .padding(.top, Space.p20)
        .padding(.bottom, Space.p4)
    }

    /// A project's row; dragging it onto another puts it there and sorts the projects by hand
    /// from the order shown. `all` is that order, the folded ones included. Its settings are in
    /// its context menu, and the project's own header.
    private func row(_ project: ProjectGroup, among all: [ProjectGroup]) -> some View {
        SidebarRow(
            title: project.name, symbol: "shippingbox",
            icon: ProjectIcon(projectId: project.projectId, name: project.name, image: fleet.projectIcon(project.projectId),
                              size: Self.icon),
            selected: item == .project(project.id)
        ) { select(.project(project.id)) }
        .contextMenu {
            if project.projectId != nil {
                Button("Project settings", systemImage: "gearshape") {
                    select(.project(project.id))
                    pages.open(.projectSettings(projectId: project.id))
                }
            }
        }
        .draggable(project.id)
        .dropDestination(for: String.self) { ids, _ in
            guard let moved = ids.first, project.projectId != nil else { return false }
            let order = ProjectOrder.move(moved, onto: project.id, in: all.compactMap(\.projectId))
            manual = order.joined(separator: "\n")
            sort = .manual
            return true
        }
    }
}

/// The sidebar collapsed to a rail of icons, leaving the room to the session. It lists what the
/// sidebar does, in the same order, the quiet projects folded away; its search opens the
/// sidebar to type in.
private struct SidebarRail: View {
    let fleet: Fleet
    @Binding var item: SidebarItem
    @Binding var session: SessionKey?
    @Binding var collapsed: Bool
    let order: ProjectOrder
    let search: () -> Void
    @Environment(\.pages) private var pages
    #if os(macOS)
    @Environment(\.openSettings) private var openSettings
    #endif

    var body: some View {
        let lists = fleet.lists
        // The sidebar's rows and gaps, icons alone: the same order, rhythm and selection.
        VStack(spacing: Space.p2) {
            // The collapse toggle where the sidebar's is, under the traffic lights.
            IconButton(symbol: "sidebar.left", help: "Expand the sidebar", shortcut: .sidebar) { collapsed = false }
                .frame(height: Sidebar.topBar, alignment: .bottom)
            IconButton(symbol: "magnifyingglass", help: "Search", action: search)
                .padding(.bottom, Space.p12)
            ForEach(Sidebar.sections(fleet), id: \.title) { section in
                rail(section.symbol, section.title, section.item)
            }
            divider
            ScrollView {
                VStack(spacing: Space.p2) {
                    rail(Switcher.chatSymbol, "Chats", .chats)
                    ForEach(order.folded(lists.projects, open: item).shown) { project in
                        rail("shippingbox", project.name, .project(project.id),
                             icon: ProjectIcon(projectId: project.projectId, name: project.name,
                                               image: fleet.projectIcon(project.projectId), size: Sidebar.icon))
                    }
                }
            }
            .scrollIndicators(.never)
            Spacer(minLength: 0)
            StalledWork(machines: lists.machines, compact: true) { hostId in
                if item != .hub(.machines) { session = nil }
                item = .hub(.machines)
                if let hostId { pages.open(.machine(hostId)) }
            }
            #if os(macOS)
            IconButton(symbol: "gearshape", help: "Settings") { openSettings() }
                .padding(.top, Space.p8)
            #endif
        }
        .padding(.bottom, Space.p12)
        .frame(maxHeight: .infinity, alignment: .top)
    }

    /// The gap between the sections and the projects, where the sidebar has a heading.
    private var divider: some View {
        Rectangle().fill(Theme.stroke).frame(width: Space.p20, height: 1).padding(.vertical, Space.p12)
    }

    /// A section or project's button.
    private func rail(
        _ symbol: String, _ title: String, _ target: SidebarItem, icon: ProjectIcon? = nil
    ) -> some View {
        let selected = item.selects(target)
        return Button {
            if item != target { session = nil }
            item = target
        } label: {
            Group {
                if let icon { icon } else { Image(systemName: symbol) }
            }
                .font(Theme.body)
                .foregroundStyle(selected ? Theme.text : Theme.secondary)
                .frame(width: SidebarRow.height + Space.p8, height: SidebarRow.height)
                .background(selected ? Theme.selected : .clear, in: .rect(cornerRadius: Radius.sm))
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .help(title)
        // Named by its title, not the symbol.
        .accessibilityLabel(title)
    }
}

/// A section or project in the sidebar, as a Mac source list's: its icon and title, with no
/// counts; the selected one filled.
private struct SidebarRow: View {
    /// A row's height: the Mac's sidebar rows are a little shorter than a list's.
    static let height = Theme.rowHeight - Space.p6
    let title: String
    let symbol: String
    /// A project's tile, in the symbol's place.
    var icon: ProjectIcon?
    let selected: Bool
    /// A sub-item of the row above: no icon, its label under that row's.
    var indented = false
    /// How many things there need you, in a red badge at the trailing edge; none for 0.
    var badge = 0
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: Sidebar.gap) {
                Group {
                    if let icon { icon } else if indented { Color.clear } else { Image(systemName: symbol) }
                }
                    .frame(width: Sidebar.icon)
                    .foregroundStyle(selected ? Theme.text : Theme.secondary)
                Text(title).foregroundStyle(indented && !selected ? Theme.secondary : Theme.text).lineLimit(1)
                Spacer(minLength: 0)
                if badge > 0 { CountBadge(count: badge) }
            }
            .font(Theme.body)
            .padding(.horizontal, Sidebar.inset)
            .frame(height: indented ? ControlHeight.md : Self.height)
            .background(selected ? Theme.selected : hovering ? Theme.hover : .clear,
                        in: .rect(cornerRadius: Radius.sm))
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
    }
}

/// A project's tasks, or the chats, a search finds, as the Board's rows: first its sessions'
/// pending asks under Needs you, each answered in its row (`AskRow`), which stands for its
/// session's task below; then sectioned as the sort
/// menu orders them, a section a day by default, a dot on those waiting for you; the archived
/// ones last, folded away until asked for. A row's line names its branch, after its machine
/// while the list's sessions run on more than one. Archiving the open task opens the next.
// screen: project-sessions
struct ProjectSessions: View {
    let fleet: Fleet
    let live: [SessionSummary]
    let archived: [SessionSummary]
    let query: String
    /// The project whose sessions' pending asks lead the list; `nil` for Chats.
    var projectId: String?
    /// Where a tapped session opens beside the list; `nil` pushes it.
    var selection: Binding<SessionKey?>?
    /// On iPhone, the draft open and which of the drafts are the list's: their rows (`DraftRows`)
    /// lead it. The Mac and iPad show them above the list.
    var drafting: (draft: Binding<Draft?>, shows: (Draft) -> Bool)?
    var drafts: PromptDrafts = .shared
    /// Whether it lists Chats, whose empty state says so.
    var chats = false
    @AppStorage(BoardSort.sessionsKey) private var sort = BoardSort.standard
    @State private var showsArchived = false
    @Environment(\.undoManager) private var undoManager

    var body: some View {
        let asks = Self.asks(fleet.pendingAsks, projectId: projectId, query: query)
        let open = Self.open(live, query: query, asked: Set(asks.map(fleet.key(of:))))
        let archived = TaskTree.trees(self.archived).filter { $0.matches(query) }
        let sections = BoardSection.sections(open, by: sort, now: .now)
        let rows = sections.flatMap(\.trees) + (showsArchived ? archived : [])
        let machines = Self.spansMachines(live + self.archived)
        let undrafted = drafting.map { DraftRows.isEmpty(in: fleet, drafts: drafts, query: query, shows: $0.shows) } ?? true
        List {
            if let drafting {
                DraftRows(fleet: fleet, draft: drafting.draft, drafts: drafts, query: query, listed: true,
                          shows: drafting.shows)
            }
            if !asks.isEmpty {
                TaskSectionHeading(title: "Needs you", count: asks.count, needsYou: true)
                ForEach(asks) { ask in
                    AskListRow(fleet: fleet, ask: ask, open: { openAsk(ask) }).equatable()
                        #if os(iOS)
                        .taskListRow()
                        #endif
                }
            }
            if open.isEmpty && archived.isEmpty && undrafted && asks.isEmpty {
                Group {
                    if query.isEmpty {
                        if chats {
                            EmptyState(symbol: Switcher.chatSymbol, title: "No chats yet",
                                       message: "A chat is a session about no project: ask anything.")
                        } else {
                            EmptyState(symbol: "tray", title: "No sessions yet")
                        }
                    } else {
                        EmptyState(symbol: "magnifyingglass", title: "No results", message: "No session matches “\(query)”.")
                    }
                }
                .taskListRow()
            }
            ForEach(sections) { section in
                if !section.title.isEmpty {
                    TaskSectionHeading(title: section.title, count: section.trees.count)
                }
                ForEach(section.trees) { row($0, machines: machines) }
            }
            if !archived.isEmpty {
                ArchivedDisclosure(count: archived.count, shown: $showsArchived)
                if showsArchived {
                    ForEach(archived) { row($0, machines: machines) }
                }
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .environment(\.defaultMinListRowHeight, 0)
        #if os(macOS)
        .frame(maxWidth: 760)
        .frame(maxWidth: .infinity, alignment: .leading)
        #endif
        .modifier(TaskListNavigation(fleet: fleet, rows: rows, selection: selection) {
            $0.toggleArchived(fleet: fleet, undoManager: undoManager)
        })
    }

    private func row(_ tree: TaskTree, machines: Bool) -> some View {
        TaskListRow(tree: tree, fleet: fleet, selection: selection,
                    context: Self.context(tree.lead, machines: machines)) {
            tree.toggleArchived(fleet: fleet, undoManager: undoManager)
        }
        .equatable()
        #if os(iOS)
        // iOS takes an equatable row's list-row settings only from outside it: inside, its
        // separators and black cell background came back.
        .taskListRow()
        #endif
    }

    /// The asks of `projectId`'s sessions a search finds, the newest first; none for Chats.
    nonisolated static func asks(_ asks: [HubAsk], projectId: String?, query: String) -> [HubAsk] {
        guard let projectId else { return [] }
        let query = query.trimmingCharacters(in: .whitespaces)
        return asks.filter { ask in
            ask.ask.projectId == projectId
                && (query.isEmpty || ask.title.localizedCaseInsensitiveContains(query) || ask.line.localizedCaseInsensitiveContains(query))
        }.reversed()
    }

    /// The open tasks a search finds, but those whose session has its ask's row above them,
    /// which opens it: `asked` holds those sessions.
    nonisolated static func open(_ live: [SessionSummary], query: String, asked: Set<SessionKey>) -> [TaskTree] {
        TaskTree.trees(live).filter { $0.matches(query) && !asked.contains($0.lead.key) }
    }

    /// Opens the session that asks beside the list, or pushes it.
    private func openAsk(_ ask: HubAsk) {
        if let selection { selection.wrappedValue = fleet.key(of: ask) } else { fleet.open(ask) }
    }

    /// Whether `sessions` run on more than one machine, so their rows name theirs.
    nonisolated static func spansMachines(_ sessions: [SessionSummary]) -> Bool {
        Set(sessions.map(\.machine)).count > 1
    }

    /// What a row's line says before what its task is doing: its machine when `machines`, then
    /// its branch.
    nonisolated static func context(_ session: SessionSummary, machines: Bool) -> String {
        [machines ? session.machine : "", session.branch].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// The project header's live status: how many of its tasks wait for you and work, then how
    /// many it has, archived ones too.
    nonisolated static func status(live: [SessionSummary], archived: [SessionSummary], noun: Noun = .task) -> String {
        let open = TaskTree.trees(live)
        let total = open.count + TaskTree.trees(archived).count
        let waiting = open.filter { $0.state == .waitingForYou }.count
        let working = open.filter { $0.state == .working }.count
        return [
            waiting > 0 ? "\(waiting) needs you" : "",
            working > 0 ? "\(working) working" : "",
            noun.count(total),
        ].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// The status for a narrow pane: how many tasks wait for you, then how many there are.
    nonisolated static func shortStatus(live: [SessionSummary], archived: [SessionSummary], noun: Noun = .task) -> String {
        let open = TaskTree.trees(live)
        let waiting = open.filter { $0.state == .waitingForYou }.count
        let total = open.count + TaskTree.trees(archived).count
        return [waiting > 0 ? "\(waiting) needs you" : "", noun.count(total)].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// What a list counts: a project's tasks, or Chats' chats.
    enum Noun: Sendable {
        case task, chat

        func count(_ count: Int) -> String {
            let word = self == .task ? "task" : "chat"
            return count == 1 ? "1 \(word)" : "\(count) \(word)s"
        }
    }
}
