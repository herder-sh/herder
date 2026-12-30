import Herder
import SwiftUI

/// A session: its transcript live, what it asks pinned above the composer, and the controls
/// to prompt, interrupt, answer and switch.
// screen: session
struct SessionView: View {
    let fleet: Fleet
    let key: SessionKey
    var drafts: PromptDrafts = .shared
    /// Opens another session (a child); `nil` pushes it.
    var open: ((SessionKey) -> Void)?

    var body: some View {
        // A session a hub replicates is listed from its host or from the hub as they
        // connect and drop. The view stays as it is, and shows the copy that has the most of
        // the session: nothing it shows goes away for a connection.
        SessionPane(fleet: fleet, key: fleet.source(for: key), opened: key, drafts: drafts, open: open)
    }
}

extension EnvironmentValues {
    /// Lets hosted view tests mark a programmatic viewport move as a reader gesture.
    @Entry var observeTranscriptScroll: (@MainActor (
        @escaping @MainActor (Bool) -> Void, @escaping @MainActor () -> Bool
    ) -> Void)? = nil
}

/// The session `opened`, shown from `key`: itself, or another copy of it; see
/// `Fleet.source(for:)`. What the view keeps (its scroll, the draft, the terminal) goes by
/// `opened`, so it stays when `key` moves to another copy.
private struct SessionPane: View {
    let fleet: Fleet
    let key: SessionKey
    let opened: SessionKey
    let drafts: PromptDrafts
    /// Opens another session (a child); `nil` pushes it.
    var open: ((SessionKey) -> Void)?
    @State private var pushedFork: SessionKey?
    /// Who this view is to `Fleet`, which knows what each one shows.
    @State private var viewId = UUID()
    @Environment(\.sessionPath) private var path
    /// Whether the session's host has been out of reach for `Fleet.awayDelay`.
    @State private var awayLong = false
    @State private var showsTerminal = false
    @State private var showsPRs = false
    /// The connection card of the session's machine, opened from the status line.
    @State private var showsConnection = false
    @AppStorage("listHidden") private var listHidden = false
    @Environment(\.pages) private var pages
    @AppStorage("inspectorShown") private var inspectorShown = false
    /// Whether a personal agent's chat shows everything the agent does.
    @AppStorage(AgentChat.activityKey) private var activity = false
    /// The inspector as a sheet, on compact width; not kept, unlike the pane.
    @State private var inspectorSheet = false
    @AppStorage("inspectorTab") private var inspectorTab = InspectorTab.activity
    /// The agent the inspector shows open on its Agents tab.
    @State private var inspectedAgent: SessionId?
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    private var compact: Bool { sizeClass == .compact }
    #else
    private let compact = false
    #endif
    /// The agent's chat over a page is as narrow as a phone, and has a header of its own.
    @Environment(\.inAgentPanel) private var inAgentPanel
    private var inspector: InspectorPresentation { InspectorPresentation(compact: compact || inAgentPanel) }
    /// The block at the top of the transcript, for the checkpoint rail.
    @State private var top = TranscriptTop()
    /// The reader follows the transcript's end; see `FollowsEnd`. A jump to a block stops it.
    @State private var followsEnd = true
    /// Where the reader is up the transcript, by the rows they read; see `TranscriptPlace`.
    @State private var place = TranscriptPlace()
    /// The rows whose texts can be selected from; see `NearRows`.
    @State private var near = NearRows()
    /// The blocks laid out; see `TranscriptWindow`.
    @State private var window = TranscriptWindow()
    @State private var find = TranscriptFind()
    /// Queue and draft content scroll within a bounded area instead of hiding the transcript.
    @State private var controlsHeight: CGFloat = 0
    /// The folded blocks shown open, by id; outside the rows, so a row drawn again keeps them.
    @State private var expanded: Set<String> = []
    /// Each artifact's page height as last measured, kept for the same reason.
    @State private var pageHeights = PageHeights()
    @State private var actions = TranscriptActions()
    /// The transcript's width, for its column's insets.
    @State private var transcriptWidth: CGFloat = 0

    var body: some View {
        let model = fleet.session(key)
        let listed = fleet.listed(key)
        // The person's agent is listed apart from the sessions.
        let agent = fleet.lists.agent.flatMap { $0.key == listed ? $0 : nil }
        let summary = agent ?? fleet.lists.projects.lazy.flatMap(\.sessions).first { $0.key == listed }
        let passageComments = model.flatMap { model -> PassageComments? in
            guard !showsTerminal, readOnly(model, summary) == nil else { return nil }
            return drafts.passageComments(for: PromptDrafts.key(opened, in: fleet))
        }
        let offline = self.offline(summary)
        let blocks = SessionHeading.transcript(fleet.transcript(key, activity: activity), offline: offline)
        let matches = find.shown ? find.matches(blocks) : []
        GeometryReader { pane in
        let controlsBudget = max(1, pane.size.height / 2)
        VStack(spacing: 0) {
            let parent = model?.parent == nil ? nil : fleet.parent(of: key)
            if let parent {
                ChildBanner(fleet: fleet, parent: parent, open: open)
            }
            if let machine = fleet.machines.first(where: { $0.hostId == key.hostId }),
               let actsFor = model?.parent == nil ? model?.actsFor : parent.flatMap({ fleet.session($0)?.actsFor }) {
                ActsForBanner(fleet: fleet, machine: machine, actsFor: actsFor)
            }
            if !inAgentPanel {
                header(model, summary, agent: agent != nil)
                Rectangle().fill(agent == nil ? Theme.stroke : Theme.accent.opacity(0.4)).frame(height: 1)
            }
            if showsTerminal {
                TerminalPane(fleet: fleet, key: opened)
            } else {
            // The transcript takes the height the header and the controls leave. Asked how tall
            // it would be, a scroll view lays its whole content out to answer, at each size the
            // stack tries: on every token a turn streams.
            Color.clear.overlay {
            ScrollViewReader { proxy in
            ScrollView {
                // Only the blocks of `window`, each under its own id: a long session lays out the
                // rows around the reader.
                // Its jumps (the rail, Find, the arrow to the end) go unanimated: rows can still
                // resize while an animated one is on its way, and it lands where they were.
                TranscriptColumn(place: place) {
                    if fleet.loadingEarlier(key) {
                        HStack(spacing: Space.p8) {
                            ProgressView().controlSize(.small).tint(Theme.secondary)
                            Text("Loading earlier messages").font(Theme.meta).foregroundStyle(Theme.tertiary)
                        }
                        .frame(maxWidth: .infinity)
                        .accessibilityIdentifier("loadingEarlier")
                    }
                    if model?.loaded != true && blocks.isEmpty {
                        VStack(spacing: Space.p8) {
                            ProgressView().controlSize(.small).tint(Theme.secondary)
                            Text("Loading messages").font(Theme.meta).foregroundStyle(Theme.tertiary)
                        }
                        .frame(maxWidth: .infinity).padding(Space.p40)
                    } else if blocks.isEmpty && model?.status != .waitingForCapacity && !asks(model, summary) {
                        // Not while a request waits below: the session has started, it asks.
                        EmptyState(symbol: "text.bubble", title: "No messages yet",
                                   message: "Send a message below to start.")
                    }
                    ForEach(blocks[window.range(in: blocks)]) { block in
                        TranscriptBlockView(block: block, fleet: fleet, key: key, open: open)
                            .equatable()
                            .environment(\.findHighlight, find.highlight(block.id))
                            // The last ones, and one that comes at the end, are in view at once.
                            .near(near.row(block.id, near: blocks.suffix(8).contains { $0.id == block.id }))
                            .layoutValue(key: TranscriptColumn.Row.self, value: block.id)
                    }
                    // A turn waiting for its usage limit to reset says so in its failure's card.
                    // Not while the host is out of reach: what it said last no longer holds.
                    if model?.loaded == true && model?.status == .waitingForCapacity && model?.retryAt == nil && !offline {
                        let resources = fleet.machines.first { $0.hostId == key.hostId }?.resources
                        WaitingForCapacityNote(load: resources.map(TurnLoad.init)) { pages.open(.machine(key.hostId)) }
                    }
                    // The bottom margin is the stack's spacing above this row.
                    Color.clear.frame(height: 1).id(TranscriptEnd.id)
                        .background(ScrollProbe(place: place))
                }
                .scrollTargetLayout()
                .frame(maxWidth: .infinity, alignment: .leading)
                // In the session's column, so a user's message ends on the composer's right edge.
                // By padding from the measured width, not `SessionColumnLayout`: a layout that
                // sized the stack itself left the end of a long session blank on the Mac.
                .padding(.leading, SessionColumn.insets(in: transcriptWidth).leading)
                .padding(.trailing, SessionColumn.insets(in: transcriptWidth).trailing)
                .padding(.top, SessionColumn.transcriptMargin)
            }
            .scrollDismissesKeyboard(.interactively)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { transcriptWidth = $0 }
            .accessibilityIdentifier("transcript")
            .modifier(FollowsEnd(key: opened, blocks: blocks, top: top, place: place, near: near, proxy: proxy, follows: $followsEnd,
                                 window: $window))
            .onChange(of: blocks.count, initial: true) {
                actions.scroll = { id, anchor in jump(to: id, anchor: anchor, blocks, proxy) }
            }
            .id(opened)
            .onChange(of: find.current) {
                guard let id = find.current else { return }
                // A match in a turn's folded work opens it.
                if let block = blocks.first(where: { $0.id == id }) { expanded.formUnion(find.opens(block)) }
                jump(to: id, anchor: .center, blocks, proxy)
            }
            .overlay(alignment: .topTrailing) {
                if find.shown {
                    FindBar(find: $find, matches: matches).padding(Space.p12)
                }
            }
            .overlay(alignment: .leading) {
                // Hover is how the rail reads; a phone has none, and no margin to spare. Not
                // built there either: the view builds it on every round a turn streams.
                if !compact, !inAgentPanel, case let checkpoints = Checkpoints(blocks), checkpoints.items.count > 1 {
                    CheckpointRail(checkpoints: checkpoints, top: top) { id in jump(to: id, anchor: .top, blocks, proxy) }
                }
            }
            }
            }
            if let model {
                #if os(macOS)
                // The requests stay outside the composer's scroll: in it, a long question's card
                // took its whole height and scrolled its top, the question, out of view. Here a
                // card short of room gives way in its own text, as on the iPhone.
                if asks(model, summary) {
                    requests(model, summary)
                        .frame(maxHeight: controlsBudget, alignment: .bottom)
                        .modifier(ControlsColumn(top: Space.p8, bottom: 0))
                }
                ScrollView {
                    composer(model, summary)
                        .modifier(ControlsColumn(top: Space.p8, bottom: Space.p12))
                        .frame(maxWidth: .infinity)
                        .fixedSize(horizontal: false, vertical: true)
                        .onGeometryChange(for: CGFloat.self, of: { ceil($0.size.height) }) { height in
                            if height.isFinite, abs(controlsHeight - height) > 0.5 { controlsHeight = height }
                        }
                }
                .frame(height: min(controlsHeight > 0 ? controlsHeight : controlsBudget, controlsBudget))
                .scrollDisabled(controlsHeight <= controlsBudget)
                .defaultScrollAnchor(.bottom)
                .accessibilityIdentifier("session-controls-viewport")
                #else
                controls(model, summary)
                #endif
            }
            }
        }
        .environment(\.prLinks, PRLinks(linkablePRs))
        .environment(\.transcriptExpanded, $expanded)
        .environment(\.transcriptActions, actions)
        .onChange(of: compact, initial: true) {
            actions.showAgents = { child in
                inspectedAgent = child
                inspectorTab = InspectorTab.agents
                switch inspector {
                case .pane: inspectorShown = true
                case .sheet: inspectorSheet = true
                }
            }
        }
        .environment(\.pageHeights, pageHeights)
        .environment(\.passageComments, passageComments)
        .background(.ground)
        .safeAreaInset(edge: .trailing, spacing: 0) {
            if inspector == .pane && inspectorShown {
                HStack(spacing: 0) {
                    Rectangle().fill(Theme.stroke).frame(width: 1)
                    SessionInspector(fleet: fleet, key: key, agent: $inspectedAgent, open: openChild).frame(width: 300)
                }
            }
        }
        .onChange(of: opened) { old, _ in
            followsEnd = true
            window = TranscriptWindow()
            window.turnRuns = model?.turn != nil
            place.reset()
            showsTerminal = false
            find = TranscriptFind()
            expanded = []
            inspectedAgent = nil
            pageHeights = PageHeights()
            showsPRs = false
            fleet.unwatch(old, by: viewId)
            fleet.watch(opened, by: viewId)
        }
        .onChange(of: model?.turn != nil, initial: true) { _, runs in window.turnRuns = runs }
        .onAppear { fleet.watch(opened, by: viewId) }
        .task(id: key) { await fleet.showLatest(key) }
        .onDisappear { fleet.unwatch(opened, by: viewId) }
        // Its keys are the menu bar's; a fork pushed over it takes them.
        .focusedSceneValue(\.sessionCommands, pushedFork == nil && !inAgentPanel ? commands(model, passageComments: passageComments) : nil)
        .navigationDestination(isPresented: Binding(
            get: { pushedFork != nil }, set: { if !$0 { pushedFork = nil } }
        )) {
            if let key = pushedFork { SessionView(fleet: fleet, key: key, drafts: drafts) }
        }
        .sheet(isPresented: $inspectorSheet) {
            SessionInspector(fleet: fleet, key: key, agent: $inspectedAgent, open: openChild)
                .presentationDetents([.medium, .large])
                .layer(.sheet)
                .presentationBackground(Theme.sheet)
        }
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .toolbar {
            if compact, !inAgentPanel {
                ToolbarItemGroup(placement: .topBarTrailing) {
                    prChip(inToolbar: true)
                    if let model { actionsMenu(model, threads: summary?.threads ?? [], inToolbar: true) }
                    if agent == nil { AgentBarButton(fleet: fleet) }
                }
            }
        }
        #endif
        }
    }

    /// Scrolls the transcript to the block `id`. The reader no longer follows the end, unless
    /// the block is at it: the rows the jump lays out, resizing the content as it lands, would
    /// take them back there.
    private func jump(to id: String, anchor: UnitPoint, _ blocks: [TranscriptBlock], _ proxy: ScrollViewProxy) {
        followsEnd = false
        place.letGo()
        #if os(iOS)
        if let index = blocks.firstIndex(where: { $0.id == id }) {
            near.come(blocks[max(0, index - 8)..<min(blocks.count, index + 9)].map(\.id))
        }
        #endif
        if window.show(id, in: blocks) {
            // Once its rows are there to go to.
            onMainRunLoop(after: 0) {
                place.letGo()
                proxy.scrollTo(id, anchor: anchor)
            }
        } else {
            proxy.scrollTo(id, anchor: anchor)
        }
    }

    // MARK: Header

    /// The header, between the transcript's left edge and the composer's right one: the title,
    /// the status and the branch, then a row of header buttons centred on the title's first
    /// line. On a phone the navigation bar holds the buttons, and the title gets the whole width.
    /// The person's agent's is tinted, under its own mark.
    private func header(_ model: SessionModel?, _ summary: SessionSummary?, agent: Bool) -> some View {
        SessionColumnLayout {
            if compact {
                heading(model, summary, agent: agent)
            } else {
                HStack(alignment: .titleLine, spacing: Space.p16) {
                    heading(model, summary, agent: agent)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    buttons(model, summary)
                }
            }
        }
        // 12 points over the 28 point title line centre it in `Theme.headerHeight`, on the line
        // of the list pane's title and the sidebar's top bar.
        .padding(.vertical, compact ? Space.p4 : Space.p12)
        .frame(minHeight: compact ? nil : Theme.headerHeight)
        // Up under the phone's navigation bar too.
        .background(agent ? Theme.accent.opacity(0.09) : .clear)
    }

    /// The title, at most two lines on a Mac and whole on a phone, and the status line under it,
    /// never beside it. The branch shows under the composer,
    /// the rest of the session's detail in the inspector.
    @ViewBuilder
    private func heading(_ model: SessionModel?, _ summary: SessionSummary?, agent: Bool) -> some View {
        if agent {
            HStack(alignment: .center, spacing: Space.p12) {
                AgentMark(name: fleet.agentName, size: 30)
                titleAndStatus(model, summary, agent: true)
            }
            // Two lines beside the mark, in the height of any session's header.
            #if os(macOS)
            .navigationTitle(fleet.agentName)
            #endif
        } else {
            titleAndStatus(model, summary, agent: false)
        }
    }

    private func titleAndStatus(_ model: SessionModel?, _ summary: SessionSummary?, agent: Bool) -> some View {
        VStack(alignment: .leading, spacing: Space.p4) {
            Text(summary?.title ?? model?.title ?? "Session")
                .font(Theme.page).foregroundStyle(Theme.text).lineLimit(compact ? nil : 2)
                .fixedSize(horizontal: false, vertical: true)
                .titleLine()
                .accessibilityAddTraits(.isHeader)
            // One line, so a narrow header truncates where it runs on rather than wrapping
            // its parts beside each other. A button: it opens the machine's connection card.
            Button { showsConnection = true } label: {
                HStack(spacing: Space.p6) {
                    let state = agent ? model?.agentState(fleet.queue(of: key), activity: activity)
                        : model?.headerState(fleet.queue(of: key), activity: activity) ?? .idle
                    let offline = !agent && SessionHeading.saysOffline(state: state, offline: self.offline(summary))
                    if offline { ReachMark(reach: .offline) }
                    else if let state { StatusGlyph(state: state, size: 7) }
                    let detail = SessionHeading.detail(project: summary?.project, machine: summary?.machine,
                                                       archiving: fleet.archiving.contains(key))
                    if agent {
                        // Where it works, not the machine it runs on: the inspector names that.
                        let said = state == nil ? nil : model?.stateLabel
                        let place = PersonalAgentText.place(state: said, compact: compact)
                        if said != nil { stateLine(model, place) }
                        else { Text(place).foregroundStyle(Theme.secondary).lineLimit(1) }
                    } else if model?.status == .needsLogin {
                        NeedsSignInChip()
                        if !detail.isEmpty { Text(detail).foregroundStyle(Theme.tertiary).lineLimit(1) }
                    } else {
                        // Whole, else without the machine, else the state alone: never cut, so
                        // "Catching up…" beside it is the line's only ellipsis.
                        ViewThatFits(in: .horizontal) {
                            stateLine(model, detail, offline: offline)
                            if let project = summary?.project, !project.isEmpty, detail != project {
                                stateLine(model, project, offline: offline)
                            }
                            stateLine(model, "", offline: offline)
                        }
                    }
                    // Offline already says what its signal would.
                    if !offline, let machine = fleet.machines.first(where: { $0.hostId == key.hostId }) {
                        SignalLabel(signal: ConnectionSignal(machine, among: fleet.machines))
                    }
                    CatchingUpMark(catchingUp: fleet.catchingUp(key), labelled: true)
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .font(Theme.meta)
            .help("How this device reaches the machine")
            .accessibilityIdentifier("session-connection")
            .connectionCard(isPresented: $showsConnection, fleet: fleet, hostId: key.hostId, pages: pages)
        }
    }

    /// The session's state, or "Offline" while its host is out of reach, then `detail` after a dot.
    private func stateLine(_ model: SessionModel?, _ detail: String, offline: Bool = false) -> some View {
        let state = model?.headerState(fleet.queue(of: key), activity: activity)
        let label = offline ? SessionHeading.offline : (state == model?.state ? model?.stateLabel : state?.label)
        return (Text(label ?? "")
            .foregroundStyle(state == .needsYou && !offline ? Theme.attention : Theme.secondary)
         + Text(detail.isEmpty ? "" : " · " + detail).foregroundStyle(Theme.tertiary))
            .lineLimit(1)
    }

    /// The header's buttons, icons with their tooltips: the PRs, the terminal, find, the
    /// inspector, the list (on the Mac) and the session's menu, which holds the linked thread. They keep
    /// their size; the title, status and branch take what is left.
    private func buttons(_ model: SessionModel?, _ summary: SessionSummary?) -> some View {
        HStack(spacing: HeaderControl.spacing) {
            prChip(inToolbar: false)
            if ownsTerminal, model?.state != .archived {
                HeaderButton(symbol: showsTerminal ? "text.bubble" : "terminal", selected: showsTerminal) {
                    showsTerminal.toggle()
                }
                    .accessibilityLabel(showsTerminal ? "Chat" : "Terminal")
                    .help(showsTerminal ? "Back to the chat" : "A shell in this session's worktree", shortcut: .terminal)
            }
            if !showsTerminal {
                HeaderButton(symbol: "magnifyingglass", selected: find.shown) { toggleFind() }
                    .accessibilityLabel("Find in transcript")
                    .help("Find in the transcript", shortcut: .find)
            }
            HeaderButton(symbol: "info.circle", selected: inspector == .pane && inspectorShown) {
                showInspector()
            }
                .accessibilityLabel("Inspector")
                .help("Activity and details", shortcut: .inspector)
            #if os(macOS)
            HeaderButton(symbol: listHidden ? "sidebar.squares.left" : "rectangle.expand.vertical") {
                listHidden.toggle()
            }
                .accessibilityLabel(listHidden ? "Show the session list" : "Hide the session list")
                .help(listHidden ? "Show the session list" : "Give the session the whole width", shortcut: .sessionList)
            #endif
            if let model {
                actionsMenu(model, threads: summary?.threads ?? [], inToolbar: false)
            }
        }
        .fixedSize()
    }

    private var ownsTerminal: Bool {
        fleet.machines.first(where: { $0.hostId == opened.hostId })?.role == .owner
    }

    private func toggleFind() { find.shown.toggle() }

    /// The header buttons' actions, for the menu bar (`HerderCommands`), which holds their keys.
    private func commands(_ model: SessionModel?, passageComments: PassageComments?) -> SessionCommands {
        #if os(macOS)
        let list: (() -> Void)? = { listHidden.toggle() }
        #else
        let list: (() -> Void)? = nil
        #endif
        return SessionCommands(
            passageComments: passageComments,
            terminal: ownsTerminal && model?.state != .archived ? { showsTerminal.toggle() } : nil,
            showsTerminal: showsTerminal,
            find: showsTerminal ? nil : { toggleFind() },
            inspector: { showInspector() },
            list: list,
            listHidden: listHidden)
    }

    /// The pull requests `#123` in the transcript can name: the session tree's, then the
    /// project's, whose repository the rest are in.
    private var linkablePRs: [PullRequest] {
        let tree = PRRollup(of: key, session: fleet.session, children: fleet.lists.children).all
        let project = fleet.lists.projects.first { $0.sessions.contains { $0.key == key } }?
            .sessions.flatMap(\.prs) ?? []
        return tree + project
    }

    /// Opens a child from the inspector: beside the list, else pushed, closing the sheet.
    private func openChild(_ child: SessionKey) {
        inspectorSheet = false
        push(child)
    }

    /// Opens another session: beside the list, else on the tab's stack, which knows then what
    /// shows, else over this one.
    private func push(_ session: SessionKey) {
        if let open {
            open(session)
        } else if let path {
            path.wrappedValue.append(.session(session))
        } else {
            pushedFork = session
        }
    }

    private func showInspector() {
        switch inspector {
        case .pane: inspectorShown.toggle()
        case .sheet: inspectorSheet = true
        }
    }

    /// The session tree's pull requests and their count, tinted by their state, opening their
    /// list.
    @ViewBuilder
    private func prChip(inToolbar: Bool) -> some View {
        let rollup = PRRollup(of: key, session: fleet.session, children: fleet.lists.children)
        if !rollup.all.isEmpty {
            Group {
                if inToolbar {
                    Button { showsPRs.toggle() } label: {
                        Label(rollup.chip, systemImage: "arrow.triangle.pull")
                            .labelStyle(.titleAndIcon)
                            .font(Theme.title.monospacedDigit())
                            .foregroundStyle(rollup.urgency.color)
                    }
                } else {
                    HeaderButton(symbol: "arrow.triangle.pull", title: rollup.chip, tint: rollup.urgency.color,
                                 selected: showsPRs) { showsPRs.toggle() }
                }
            }
            .help(rollup.summary)
            .accessibilityLabel(rollup.summary)
            .accessibilityIdentifier("pr-chip")
            // On compact width the popover adapts to a sheet, which PRList then frames.
            .popover(isPresented: $showsPRs, arrowEdge: .bottom) {
                PRList(fleet: fleet, key: key, rollup: rollup, presentation: PRListPresentation(compact: compact)) { child in
                    showsPRs = false
                    push(child)
                }
                .presentationCompactAdaptation(.sheet)
            }
        }
    }

    /// The session's actions. In the phone's toolbar it also holds what the wide header shows
    /// as buttons and lines: the terminal, the inspector, the branch and the fork origin.
    private func actionsMenu(_ model: SessionModel, threads: [ThreadLink], inToolbar: Bool) -> some View {
        Menu {
            if inToolbar {
                Section {
                    if ownsTerminal, model.state != .archived {
                        Button(showsTerminal ? "Chat" : "Terminal",
                               systemImage: showsTerminal ? "text.bubble" : "terminal") { showsTerminal.toggle() }
                    }
                    Button("Inspector", systemImage: "info.circle") { showInspector() }
                    if !showsTerminal {
                        Button("Find in transcript", systemImage: "magnifyingglass") { toggleFind() }
                    }
                }
            }
            if let thread = threads.last(where: { $0.url != nil }), let url = thread.url.flatMap(URL.init) {
                Link(destination: url) {
                    Label("Open \(thread.kind.label) thread", systemImage: "bubble.left.and.text.bubble.right")
                }
                Divider()
            }
            if model.agent != nil {
                Toggle("Show agent activity", systemImage: "eye", isOn: $activity)
                    .help("Show the notes your agent gets and everything it does with them")
                Divider()
            }
            if model.state != .archived {
                if model.working(fleet.queue(of: key), activity: activity) {
                    Button("Interrupt", systemImage: "stop.circle") { Task { await fleet.interrupt(key) } }
                }
                // The daemon refuses to rename a personal agent: its name is the hub's.
                if model.state.renamable, model.agent == nil {
                    Button("Rename…", systemImage: "pencil") { fleet.renaming = key }
                }
                Divider()
                Button("Archive", systemImage: "archivebox") { Task { await fleet.archive(key) } }
                    .disabled(fleet.archiving.contains(key))
            }
        } label: {
            if inToolbar {
                Label("Session actions", systemImage: "ellipsis")
            } else {
                HeaderLabel(symbol: "ellipsis")
            }
        }
        .modifier(HeaderMenuStyle(applies: !inToolbar))
        .help("More actions")
        .accessibilityLabel("Session actions")
    }

    // MARK: Controls

    private func controls(_ model: SessionModel, _ summary: SessionSummary?) -> some View {
        VStack(spacing: Space.p8) {
            requests(model, summary)
            composer(model, summary)
        }
        .modifier(ControlsColumn(top: Space.p8, bottom: Space.p12))
    }

    /// What the session and its agents ask the user, over the composer.
    private func requests(_ model: SessionModel, _ summary: SessionSummary?) -> some View {
        VStack(spacing: Space.p8) {
            ChildRequests(fleet: fleet, key: key, open: open)
            if let request = pinned(model, summary) {
                // The composer takes the user's own answer, as it would with the card gone; each
                // answer brings in the next question, and Back the one before.
                RequestCard(request: request, fleet: fleet, showsSession: false,
                            answersInComposer: readOnly(model, summary) == nil)
                    .id(request.requestId)
                    .transition(.asymmetric(insertion: .move(edge: .trailing).combined(with: .opacity),
                                            removal: .opacity))
            }
        }
        .animation(.smooth(duration: 0.25), value: pinned(model, summary)?.requestId)
    }

    /// The composer, or why there is none.
    private func composer(_ model: SessionModel, _ summary: SessionSummary?) -> some View {
        let away = self.away(summary)
        return VStack(spacing: Space.p8) {
            if let readOnly = readOnly(model, summary) {
                ComposerNote(text: readOnly, symbol: "lock")
                    .frame(minHeight: Theme.rowHeight)
                    .padding(.horizontal, Space.p12)
                    .surface(radius: Radius.lg)
            } else {
                if let away, awayLong {
                    ComposerNote(text: away, symbol: "wifi.slash")
                }
                Composer(fleet: fleet, key: key, draft: opened, model: model, drafts: drafts) { host, account in
                    Task {
                        guard let fork = await fleet.handOff(key, to: host, account: account) else { return }
                        // The person may have gone elsewhere on the tab meanwhile.
                        if open == nil, let path, path.wrappedValue.last != .session(opened) { return }
                        push(fork)
                    }
                }
                // Its own box per session: switching sessions keeps what each had typed.
                .id(opened)
            }
        }
        .task(id: away != nil) {
            awayLong = false
            guard away != nil else { return }
            try? await Task.sleep(for: Fleet.awayDelay)
            if !Task.isCancelled { awayLong = true }
        }
    }

    /// The line over the composer while the session's host is out of reach, at once.
    private func away(_ summary: SessionSummary?) -> String? {
        Fleet.away(machine: fleet.namesMachine(of: key) ? summary?.machine : nil,
                   offline: summary?.machineOffline == true,
                   reached: fleet.reachesHost(of: key))
    }

    /// Whether the composer says the host is out of reach: then the screen says only that, and
    /// nothing the host said last, such as a wait for a free slot, which no longer holds.
    private func offline(_ summary: SessionSummary?) -> Bool {
        awayLong && away(summary) != nil
    }

    /// The oldest approval, else the oldest question, on any route, as the TUI pins them.
    /// Whether a request, the session's own or one of its agents', waits above the composer.
    private func asks(_ model: SessionModel?, _ summary: SessionSummary?) -> Bool {
        model.flatMap { pinned($0, summary) } != nil || !fleet.lists.requests(under: key).isEmpty
    }

    private func pinned(_ model: SessionModel, _ summary: SessionSummary?) -> PendingRequest? {
        let held = fleet.heldAnswers(key).map(\.questionId)
        return summary.flatMap { model.pinned($0, userOnly: false, held: held) }
    }

    /// Why the session cannot be driven from here, if it cannot. A host out of reach is not
    /// one: what is typed waits in the outbox and goes once the host is back.
    private func readOnly(_ model: SessionModel, _ summary: SessionSummary?) -> String? {
        if model.state == .moved { return "Moved to another machine. Read-only here." }
        if !fleet.drivable(key) {
            let machine = fleet.namesMachine(of: key) ? summary?.machine : nil
            return "\(machine ?? "The machine") is reached only through its hub. Read-only here."
        }
        return nil
    }
}

/// The session's controls in the composer's column, on the ground.
private struct ControlsColumn: ViewModifier {
    let top: CGFloat
    let bottom: CGFloat

    func body(content: Content) -> some View {
        content
            .frame(maxWidth: SessionColumn.composer)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, SessionColumn.composerMargin)
            .padding(.top, top)
            .padding(.bottom, bottom)
            .background(.ground)
    }
}

/// Keeps the transcript at its end while the reader is there, following what comes, the
/// session's history included as it loads. Scrolled up, nothing moves what they read, but for
/// a message they send, which it scrolls to; a round arrow takes them back to the end.
/// Tells `top` the block at the top of the view.
///
/// Scrolled up, the reader's place is the rows they read (`place`): whatever moves those rows
/// while the view stays, the view moves with them.
///
/// Whether the reader follows the end is theirs: only their own scrolling (or a jump to a
/// block) changes it, never content that grows or shrinks; scrolled up, by any amount, they
/// no longer follow it, until they scroll back to it, send or press the arrow. Going to the end scrolls to
/// `TranscriptEnd`, the row after the last block, rather than to an offset: rows measured
/// again on the way there would leave the view short of the content's end or past it.
private struct FollowsEnd: ViewModifier {
    let key: SessionKey
    let blocks: [TranscriptBlock]
    let top: TranscriptTop
    let place: TranscriptPlace
    let near: NearRows
    let proxy: ScrollViewProxy
    @Binding var follows: Bool
    @Binding var window: TranscriptWindow
    @Environment(\.observeTranscriptScroll) private var observeTranscriptScroll
    /// The reader is scrolling: nothing moves the view under their hand.
    @State private var scrolling = false
    /// Rows of the session are on their way in above the reader's. The view then keeps its
    /// distance from the end, so the scroll view itself keeps the place: set back afterwards,
    /// a flick under way lost what it had moved meanwhile.
    @State private var growsAbove = false
    /// The view moves, by the reader's hand or a scroll of its own (to the top, from the
    /// status bar): its place is where it goes. Not observed.
    @State private var moving = Moving()
    /// When the reader's hand last moved the transcript: see `handJustMoved`.
    @State private var handAt: ContinuousClock.Instant?
    /// When the transcript last moved itself, to the end or back from past it, or opened there.
    @State private var movedAt: ContinuousClock.Instant?
    /// The last geometry, for `toEnd` to check where it landed. Not observed.
    @State private var latest = LatestScrollState()
    /// Not observed: logging the scroll state redraws nothing.
    @State private var log = TranscriptLog()
    /// Set only to take the view back to the content's end from past it, and cleared once the
    /// view has moved: held, the scroll view took the view back to that offset as content came.
    @State private var position = ScrollPosition()

    /// The reader's hand moved the transcript a moment ago. On the Mac a wheel's scroll phase
    /// can end before the view has moved, or as it moves with a block that comes: the move
    /// short of the end that follows is still theirs, and going back to the end would undo it.
    private var handJustMoved: Bool {
        handAt.map { ContinuousClock.now - $0 < .milliseconds(500) } ?? false
    }

    /// Back to the content's end from past it, at the offset the geometry gives: rows had
    /// just been measured smaller, or a turn's rounds folded away, and a jump to the end
    /// row then, mid-update, left it drawing nothing where it said the rows were.
    private func clamp(to state: TranscriptScrollState) {
        movedAt = .now
        latest.ends.add(state.endOffset)
        scroll(toOffset: state.endOffset)
    }

    /// Moves the view to `y`, once. The position is let go right after the layout that takes it
    /// there, and not only by the geometry that reports the move: a view that was there already
    /// reports none, and the offset kept took it back up as the next block came, no longer
    /// following the end.
    private func scroll(toOffset y: CGFloat) {
        position.scrollTo(y: y)
        latest.scrolls += 1
        let scroll = latest.scrolls
        onMainRunLoop(after: 0) {
            // Not a later one's, which it kept from ever moving the view.
            if scroll == latest.scrolls, position.y != nil { position = ScrollPosition() }
        }
    }

    /// To the end row; and if that lands short of the end, as it can on the stack's guess of
    /// where the row is, with nothing resizing after to say so, to the end's offset a moment
    /// later. A session opened 692 pt short of its end and stayed there.
    private func toEnd() {
        movedAt = .now
        if let state = latest.state { latest.ends.add(state.endOffset) }
        if window.reachesEnd(in: latest.blocks) {
            proxy.scrollTo(TranscriptEnd.id, anchor: .bottom)
        } else {
            // Once the session's last rows are there.
            window.followEnd()
            onMainRunLoop(after: 0) {
                if follows && !scrolling { proxy.scrollTo(TranscriptEnd.id, anchor: .bottom) }
            }
        }
        // Short by any amount: a jump to the end row also lands a point short, and the exact
        // move the geometry asks for then can be lost to the next layout.
        // Not once the reader's hand or wheel has moved it: the geometry kept is from before
        // their move, which SwiftUI reports later, and going to its end took back a wheel's
        // first tick up.
        onMainRunLoop(after: 0.15) {
            guard follows, !scrolling, !wheeled, !wheeledUpSinceMoved, !handJustMoved,
                  let state = latest.state, !state.fits,
                  state.shortOfEnd else { return }
            clamp(to: state)
        }
    }

    /// To the end from wherever the reader is, its last rows ready as the view gets there.
    private func readerToEnd() {
        #if os(iOS)
        near.come(blocks.suffix(8).map(\.id))
        #endif
        toEnd()
    }

    #if os(macOS)
    /// The view got shorter, by a line of the composer or the queue over it. SwiftUI takes it to
    /// the end before AppKit has made it shorter: past the end for that moment, it was put back
    /// where it was, short of the end by as much, while the geometry went on saying it is there.
    private func backToEndOnceShorter() {
        onMainRunLoop(after: 0) {
            guard follows, !scrolling, !wheeled, !wheeledUpSinceMoved, !handJustMoved else { return }
            toEnd()
        }
    }
    #endif

    /// Jumps to the end row again every 150 ms while the transcript follows its end and draws
    /// nothing, `tries` times at most. One jump can land in the middle of the update that left
    /// it blank and do nothing, and then nothing moved it until the next resize: a queued
    /// prompt's send on CI stayed blank 11 s. A jump that lands mid-update again is followed by
    /// the next.
    ///
    /// Up the transcript it goes back to the last block the reader saw: a long coordinator of
    /// tall reports, each laid out in full and folded once measured, left an iPhone blank from
    /// the header to the composer, with only the arrow to the end, and nothing moved it. The
    /// reader's own scroll keeps that block the one nearest where they are.
    private func mendBlank(tries: Int = 20) {
        onMainRunLoop(after: 0.15) {
            guard tries > 0, !scrolling, latest.blank else { return }
            if follows {
                toEnd()
            } else if !moving.now && !handJustMoved && !wheeled {
                // Not while the view still moves: rows flicked past can show none for a frame,
                // and going back then took the flick back by hundreds of points.
                backToSeen()
            }
            mendBlank(tries: tries - 1)
        }
    }

    /// To the last block the reader saw, at the top of the view.
    private func backToSeen() {
        guard let seen = latest.seen else { return }
        log.kept(drift: nil, key: key)
        place.letGo()
        proxy.scrollTo(seen, anchor: .top)
    }

    /// A mouse's wheel moved a view a moment ago: one with no scroll phase, on the Mac, is the
    /// reader's hand all the same, and the view's place is where it takes it.
    private var wheeled: Bool {
        #if os(macOS)
        Fleet.scrolling
        #else
        false
        #endif
    }

    /// A wheel went up a moment ago, and the transcript has not moved itself since: a move up is
    /// the reader's, though the wheel's scroll counts as over. On a busy Mac a tick moved the view
    /// 180 to 400 ms after its event, before its phase said so, and the view went back to the end.
    private var wheeledUpSinceMoved: Bool {
        #if os(macOS)
        guard let movedAt else { return false }
        let ago = Date.now.timeIntervalSince(Fleet.lastScroll)
        return Fleet.lastScrollUp && ago < 1 && ContinuousClock.now - movedAt > .seconds(ago)
        #else
        false
        #endif
    }

    /// The last wheel event of the scroll that just ended went up the transcript. Its own
    /// events only: one from before the scroll began is another's.
    private var wheeledUp: Bool {
        #if os(macOS)
        Fleet.lastScrollUp && Fleet.lastScroll.timeIntervalSince(moving.began) > -Fleet.scrollSettles
        #else
        false
        #endif
    }

    /// Checks the reader's place once the layout under way is done: the rows and the view
    /// report their moves one at a time, the view's before or after its rows'.
    private func checkPlaceSoon() {
        guard !place.checking else { return }
        place.checking = true
        onMainRunLoop(after: 0) {
            place.checking = false
            checkPlace()
        }
    }

    /// Up the transcript, takes the view to what the reader read where the rows moved from
    /// under it; else takes where they are as their place.
    private func checkPlace() {
        guard let state = latest.state else { return }
        #if os(iOS)
        near.moved(place.frames, visible: whereItIs(state).visible)
        #endif
        if follows { fitWindow(state.container.height) }
        let readerMoves = scrolling || moving.now || handJustMoved || wheeled
        guard !follows, !readerMoves || place.cameAbove else {
            let now = whereItIs(state)
            // Until a page coming in has settled, `keepPushedRow` does this.
            let settled = place.pushed?.settled ?? !growsAbove
            let moved = follows || !settled ? nil : place.rowsMovedUnder(now.visible)
            place.hold(now.visible)
            latest.keeps = 0
            if let moved { return move(toOffset: now.offsetY + moved) }
            if !follows {
                extendWindow(now, readerMoves: true)
                extendOnceStill()
            }
            return
        }
        switch place.place(in: state.visible) {
        case .kept:
            latest.keeps = 0
            place.hold(state.visible)
            extendWindow(state, readerMoves: readerMoves)
        case .moved(let drift) where state.offsetY + drift < -state.insetTop && window.range(in: latest.blocks).lowerBound > 0:
            // Above the first row laid out, where the view cannot go: once more rows are there.
            extendWindow(state, readerMoves: false)
        case .moved(let drift):
            log.kept(drift: drift, key: key)
            scroll(toOffset: state.offsetY + drift)
            // Until it is there: on a busy Mac a page came in above and the move was let go before
            // the layout that takes it, and nothing told of it. The reader stayed at other rows.
            // Not for ever: the view may not be able to go there.
            guard latest.keeps < 10 else { return }
            latest.keeps += 1
            onMainRunLoop(after: 0.15) {
                if latest.shown, !follows { checkPlaceSoon() }
            }
        case .outOfLayout(let id) where !latest.blocks[window.range(in: latest.blocks)].contains { $0.id == id }:
            // Gone for good, with the turn it was in folded: the place is where the view is now.
            // Kept to, every check after looked for it, and no more rows came in above.
            latest.keeps = 0
            place.hold(state.visible)
            extendWindow(state, readerMoves: readerMoves)
        case .outOfLayout(let id):
            log.kept(drift: nil, key: key)
            proxy.scrollTo(id, anchor: .top)
        }
    }

    /// At the end, tells the window how many rows a turn needs there, by the frames of those laid
    /// out: before one starts too, so that it does not begin with too few.
    private func fitWindow(_ height: CGFloat) {
        let shown = latest.blocks[window.range(in: latest.blocks)]
        guard let end = shown.last.flatMap({ place.frames[$0.id]?.maxY }) else { return }
        var tops: [CGFloat] = []
        for block in shown.reversed() {
            // Not laid out yet: once it is.
            guard let frame = place.frames[block.id] else { return }
            tops.append(end - frame.minY)
            if end - frame.minY >= 3 * height { break }
        }
        var fitted = window
        fitted.fit(tops, view: height)
        if fitted != window { window = fitted }
    }

    /// Lays out the rows ahead once the view has stood still for half a second. By the view, not
    /// the scroll's phase: a mouse's wheel leaves that at interacting. A finger on a phone's
    /// screen holds it, though it stands still.
    private func extendOnceStill() {
        guard !latest.waiting else { return }
        latest.waiting = true
        let before = latest.state
        onMainRunLoop(after: 0.5) {
            latest.waiting = false
            // Out of sight nothing says the scroll ended, and it would wait for that for good.
            guard latest.shown, !follows, let state = latest.state else { return }
            #if os(iOS)
            let still = state == before && !scrolling
            #else
            let still = state == before
            #endif
            if still { extendWindow(state, readerMoves: false) } else { extendOnceStill() }
        }
    }

    /// Up the transcript, lays out more rows before the reader comes to the last of them: five
    /// screens ahead while the view is still, more than a flick goes. While it moves, rows above
    /// only when it is about to run out of them, as laying them out holds it up.
    ///
    /// Only where the reader's place is kept, and once for a geometry: asked again before the
    /// rows it added had moved the view down, it added more, and one scroll up went all the way
    /// to the start.
    private func extendWindow(_ state: TranscriptScrollState, readerMoves: Bool) {
        guard latest.extended != state, !growsAbove else { return }
        let blocks = latest.blocks
        let screen = state.container.height
        let range = window.range(in: blocks)
        if range.lowerBound > 0, state.offsetY < (readerMoves ? Self.aheadInMotion : 5) * screen {
            latest.extended = state
            growsAbove = true
            let first = blocks[range.lowerBound].id
            place.pushed = place.frames[first].map {
                PushedRow(id: first, top: $0.minY, height: state.contentHeight, offset: state.offsetY)
            }
            window.extendUp(in: blocks)
            endGrowth()
        } else if !readerMoves, range.count > TranscriptWindow.most, state.endOffset - state.offsetY > 10 * screen,
                  let read = place.lastRead {
            latest.extended = state
            window.trimEnd(below: read, in: blocks)
        } else if range.upperBound < blocks.count, state.endOffset - state.offsetY < (range.count < TranscriptWindow.most ? 5 : 1) * screen {
            latest.extended = state
            window.extendDown(in: blocks)
        }
    }

    /// How many screens from the first row laid out more come in above while the view moves:
    /// before a flick can get there, where it would stop short.
    private static let aheadInMotion: CGFloat = 1

    /// Lets go of the end once the rows coming in above are laid out and the view has moved with
    /// them. Not after a set time: a page of tall rows took the Mac longer.
    private func endGrowth(tries: Int = 20) {
        onMainRunLoop(after: 0.1) {
            // Another session's view may have taken this one's place, and `place` with it.
            guard latest.shown else { return growsAbove = false }
            let landed = place.pushed?.landed ?? true
            let moves = keepPushedRow()
            // A row no longer laid out, in a turn that folded, never lands.
            let gone = place.pushed.map { place.frames[$0.id] == nil } ?? true
            guard landed && !moves || gone || tries == 0 else { return endGrowth(tries: tries - 1) }
            growsAbove = false
            place.pushed = nil
            checkPlaceSoon()
        }
    }

    /// Under the reader's hand, moves the view with the row that was the first as
    /// others come in above it; whether it had to. A flick that had reached that row stayed at
    /// the top as they came, so more did, and it went on to the session's start. Standing still,
    /// or with the session's history coming in above, `checkPlace` keeps the place.
    @discardableResult private func keepPushedRow() -> Bool {
        guard let state = latest.state.map(whereItIs), let top = place.pushed.flatMap({ place.frames[$0.id]?.minY }),
              let offset = place.pushed?.offsetToKeep(top: top, height: state.contentHeight, offset: state.offsetY) else { return false }
        #if os(macOS)
        let byReader = scrolling || moving.now || handJustMoved || wheeled
        #else
        // Not a tap on the status bar, which it would stop short of the top.
        let byReader = scrolling || handJustMoved
        #endif
        guard !follows, byReader, !place.cameAbove else { return false }
        move(toOffset: offset)
        return true
    }

    /// `state` with the view where the scroll view has it now: a tick of the wheel, or a frame of
    /// a fling, moves that before the geometry tells.
    private func whereItIs(_ state: TranscriptScrollState) -> TranscriptScrollState {
        var state = state
        #if os(macOS)
        if let clip = place.probe?.enclosingScrollView?.contentView {
            state.visible.origin.y += clip.bounds.minY - state.offsetY
            state.offsetY = clip.bounds.minY
        }
        #elseif os(iOS)
        if let view = place.probe?.enclosingScrollView {
            state.visible.origin.y += view.contentOffset.y - state.offsetY
            state.offsetY = view.contentOffset.y
        }
        #endif
        return state
    }

    /// Moves the view to `y` at once, under the reader's hand. A `ScrollPosition` applies at the
    /// next layout, and took back the tick of the wheel that came before it: a flick stopped up
    /// to 60 points short. By it all the same once the scroll is over, as macOS 27 then takes a
    /// scroll view moved itself back as content comes, and where the content's view is not yet
    /// tall enough to go there. On the iPhone a `ScrollPosition` ended the fling; set on the scroll
    /// view, it goes on from there.
    private func move(toOffset y: CGFloat) {
        #if os(macOS)
        guard scrolling, let view = place.probe?.enclosingScrollView, let content = view.documentView,
              y + view.contentView.bounds.height <= content.frame.height else { return scroll(toOffset: y) }
        view.contentView.scroll(to: NSPoint(x: view.contentView.bounds.minX, y: y))
        view.reflectScrolledClipView(view.contentView)
        #else
        guard scrolling, let view = place.probe?.enclosingScrollView,
              y + view.bounds.height <= view.contentSize.height else { return scroll(toOffset: y) }
        view.contentOffset.y = y
        #endif
    }

    private func scrollPhaseChanged(_ phase: ScrollPhase, state: TranscriptScrollState?) {
        // Not `tracking`, a finger resting on it before any scroll: a long press to
        // select text is not the reader leaving the end, and the arrow it showed came up
        // under the edit menu.
        let byReader = [ScrollPhase.interacting, .decelerating].contains(phase)
        if phase != .idle && !moving.now { moving.began = .now }
        moving.now = phase != .idle
        if byReader || scrolling { handAt = .now }
        log.phase(String(describing: phase), key: key)
        if byReader && !scrolling { follows = false }
        if !byReader && scrolling {
            // A wheel's phase can end before its upward tick moves the view. Keep the
            // end anchor off until the tick lands instead of anchoring at the old offset.
            if !wheeledUp, let state {
                follows = window.reachesEnd(in: blocks) && state.atEnd(within: TranscriptScrollState.endSlack)
            }
            // Let go over rows never drawn: nothing else would tell of it again.
            if latest.blank { mendBlank() }
        }
        scrolling = byReader
        if phase == .idle { checkPlaceSoon() }
    }

    func body(content: Content) -> some View {
        content
            .scrollPosition($position)
            .defaultScrollAnchor(.bottom, for: .initialOffset)
            .defaultScrollAnchor(.bottom, for: .alignment)
            // Anchored at the bottom, growth anywhere pushes what is read up; unanchored, the
            // view keeps its offset, and `TranscriptPlace` the reader's rows.
            .defaultScrollAnchor(follows || growsAbove ? .bottom : nil, for: .sizeChanges)
            .onScrollTargetVisibilityChange(idType: String.self, threshold: 0.01) { ids in
                let ids = ids.filter { $0 != TranscriptEnd.id }
                top.id = ids.first
                if let first = ids.first { latest.seen = first }
                log.visible(ids, blocks: blocks.count, key: key)
                latest.blank = TranscriptScrollState.blank(visible: ids.count, blocks: blocks.count)
                // Blank at the end: the content came out shorter (as the composer
                // grew a line, or a turn folded) and the bottom anchor took the view to where no
                // row was laid out, for seconds, until the reader scrolled. The end row is laid
                // out where a jump to it lands; after this update, not in the middle of it.
                if follows && latest.blank {
                    Task { @MainActor in toEnd() }
                    mendBlank()
                } else if latest.blank && !scrolling {
                    mendBlank()
                }
            }
            // The reader's hand on the transcript lets go of the end at once: anchored at the
            // bottom, each block that came as they dragged up the first points took them back
            // down, and a session that streams never let them leave. They follow it again if
            // they let go at the end.
            .onScrollPhaseChange { _, phase, context in
                scrollPhaseChanged(phase, state: TranscriptScrollState(context.geometry))
            }
            .onScrollGeometryChange(for: TranscriptScrollState.self, of: { TranscriptScrollState($0) }) { old, state in
                log.geometry(state, blocks: blocks.count, key: key)
                latest.state = state
                // A clamp has moved the view: let go of its offset.
                if position.y != nil { position = ScrollPosition() }
                keepPushedRow()
                checkPlaceSoon()
                guard !scrolling else { return }
                #if os(macOS)
                // The geometry can report the resize before it reports the upward offset.
                let readerScrolled = wheeled || wheeledUpSinceMoved || handJustMoved
                #else
                let readerScrolled = handJustMoved || state.scrollsToTop(from: old, ends: latest.ends.recent())
                #endif
                var next = state.follow(from: old, follows: follows, readerScrolled: readerScrolled)
                // A move up and away from the end, a moment after the transcript moved itself, is
                // that move landing on the stack's guess of its height, not the reader leaving:
                // taken as theirs, a session opened short of its end and stayed there. Unless a
                // wheel moved it: its first tick moves the view before its phase says so, and
                // was undone whenever the view had just gone to the end, as it does while a
                // session streams.
                if follows && !next.follows, !wheeled, !wheeledUpSinceMoved, let movedAt, ContinuousClock.now - movedAt < .milliseconds(500) {
                    next = TranscriptScrollState.Follow(follows: true, move: .toEnd)
                }
                // The last row laid out is not the session's: at it, the reader is not at the end.
                if !follows && !window.reachesEnd(in: blocks) { next.follows = false }
                follows = next.follows
                if follows { latest.ends.add(state.endOffset) }
                switch next.move {
                case .none: break
                case .toEnd where handJustMoved:
                    follows = false
                case .toEnd: toEnd()
                case .exact: clamp(to: state)
                case .clamp:
                    // Past the content's end, blank: what the owner's transcript did. Told, then
                    // mended.
                    log.pastEnd(state, shrank: state.shrankFromUnder(old), blocks: blocks.count, key: key)
                    clamp(to: state)
                }
                #if os(macOS)
                if follows, next.move == .none, !state.fits, state.container.height < old.container.height { backToEndOnceShorter() }
                // A text view moves the scroll view itself, which macOS 27 then takes back to the
                // end as content comes: SwiftUI is told where it is. Unless `keepPushedRow` moves it.
                if !follows, position.y == nil, Fleet.lastScrollByText, Date.now.timeIntervalSince(Fleet.lastScroll) < 1,
                   state.offsetY != old.offsetY {
                    scroll(toOffset: whereItIs(state).offsetY)
                }
                #endif
            }
            .onChange(of: follows) { _, follows in
                if follows { window.followEnd() } else { window.hold(in: blocks) }
                log.atEnd(follows, blocks: blocks.count, key: key)
            }
            .onAppear {
                // Neither is the reader leaving its end: a wheel over the list the session was
                // opened from, nor, on the iPhone, the view at the top for a moment as it opens,
                // which looks like a tap on the status bar.
                movedAt = .now
                latest.shown = true
                // Left from a page that came in as the transcript was hidden: these rows are laid
                // out anew.
                place.pushed = nil
                log.appeared(key, blocks: blocks.count)
                latest.blocks = blocks
                place.rowsMoved = { checkPlaceSoon() }
                observeTranscriptScroll?({ active in
                    scrollPhaseChanged(active ? .interacting : .idle, state: latest.state)
                }, {
                    latest.state?.atEnd(within: TranscriptScrollState.endSlack) == false
                })
            }
            .onDisappear { latest.shown = false }
            .onChange(of: blocks.count) { old, new in
                latest.blocks = blocks
                // A turn that ended folded the first block laid out into its row.
                if !follows { window.hold(in: blocks) }
                log.blocks(from: old, to: new, key: key)
            }
            .onChange(of: blocks[window.range(in: blocks)].first?.id) { old, _ in
                if old != nil && !growsAbove { place.cameAbove = true }
            }
            // The history came in, and the line that said it loads went from above the rows.
            .onChange(of: blocks.first?.id) { old, _ in
                if old != nil { place.cameAbove = true }
            }
            // A message the reader sends shows where they look for it, at the end, even when
            // they had scrolled up: out of view it looks lost.
            .onChange(of: blocks.lastSentAt) { old, sent in
                guard let sent, sent > old ?? .distantPast else { return }
                follows = true
                readerToEnd()
            }
            .overlay(alignment: .bottom) {
                // One small round arrow while the reader is up the transcript, as in Messages.
                if !follows {
                    IconButton(symbol: "arrow.down", help: "Jump to latest", bordered: true) {
                        follows = true
                        readerToEnd()
                    }
                    .floating()
                    .padding(.bottom, Space.p12)
                    .transition(.opacity)
                    .accessibilityIdentifier("transcript-new")
                }
            }
    }
}

/// Runs `body` on the main run loop `delay` seconds from now. Not a main-actor `Task`, which
/// waits behind every job queued on the main actor: in HerderKit's tests, whose windows lay out
/// in a run loop each test runs, the check after a jump to the end came 20 s late, after the
/// test had found the view still and short of its end.
@MainActor private func onMainRunLoop(after delay: TimeInterval, _ body: @escaping @MainActor () -> Void) {
    let timer = Timer(timeInterval: delay, repeats: false) { _ in MainActor.assumeIsolated { body() } }
    RunLoop.main.add(timer, forMode: .common)
}

/// Whether the transcript's view moves now, kept where setting it redraws nothing.
@MainActor private final class Moving {
    var now = false
    /// When the view last began to move.
    var began = Date.distantPast
}

/// The transcript's last geometry, kept where reading it redraws nothing.
@MainActor private final class LatestScrollState {
    var state: TranscriptScrollState?
    /// Whether the last blocks in view were none, though the transcript has some.
    var blank = false
    /// The block last at the top of the view: where the reader was, should it go blank.
    var seen: String?
    /// The session's blocks as last drawn, for what runs after a layout.
    var blocks: [TranscriptBlock] = []
    /// The geometry more blocks were last laid out for.
    var extended: TranscriptScrollState?
    /// The ends the view followed or was sent to a moment ago.
    var ends = TranscriptEnds()
    /// A check for the view standing still is due.
    var waiting = false
    /// The transcript is on screen.
    var shown = false
    /// How many times it has been scrolled to an offset.
    var scrolls = 0
    /// How many times in a row the view was moved to keep the reader's place.
    var keeps = 0
}

#if os(macOS)
/// Gives the transcript's `place` a view in its content.
private struct ScrollProbe: NSViewRepresentable {
    let place: TranscriptPlace

    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        place.probe = view
        return view
    }

    func updateNSView(_ view: NSView, context: Context) { place.probe = view }
}
#else
/// Gives the transcript's `place` a view in its content.
private struct ScrollProbe: UIViewRepresentable {
    let place: TranscriptPlace

    func makeUIView(context: Context) -> UIView {
        let view = UIView()
        view.isUserInteractionEnabled = false
        place.probe = view
        return view
    }

    func updateUIView(_ view: UIView, context: Context) { place.probe = view }
}

private extension UIView {
    /// The nearest scroll view it is in.
    var enclosingScrollView: UIScrollView? {
        var view = superview
        while let now = view {
            if let scroll = now as? UIScrollView { return scroll }
            view = now.superview
        }
        return nil
    }
}
#endif

/// The transcript's last row: its bottom margin, under the last block by the stack's spacing.
/// Following the end scrolls to it.
private enum TranscriptEnd {
    static let id = "transcript-end"
}

/// The prompt box of a session: model and permissions in the box, where it runs and on which
/// account under it; with a question pending it answers it.
private struct Composer: View {
    let fleet: Fleet
    let key: SessionKey
    /// The session as it was opened, which its draft is kept by: `key` may be another copy.
    let draft: SessionKey
    let model: SessionModel
    let drafts: PromptDrafts
    /// Hands the session off to a machine, on an account or the machine's default.
    let handOff: (HostId, AccountId?) -> Void
    @Environment(\.passageComments) private var passageComments
    /// Which composer of the draft this is; see `PromptDrafts.composer`.
    @State private var composerId = UUID()
    /// The page a message to the person's agent names, in its chat over that page.
    @Environment(\.agentPage) private var agentPage
    @AppStorage(AgentChat.activityKey) private var activity = false
    @State private var text = ""
    @State private var images: [Herder.Image] = []
    @State private var files: [PromptFile] = []

    var body: some View {
        let _ = ComposerRuns.bodies[draft, default: 0] += 1
        let machine = fleet.machines.first { $0.hostId == key.hostId }
        let accounts = machine?.accounts ?? []
        let account = accounts.first { $0.accountId == model.accountId }
        let namesMachine = fleet.namesMachine(of: key)
        // The provider is the session's; its account menu moves it to another provider's account.
        let current = ModelCatalog.Choice(provider: model.provider ?? "", model: model.model ?? "")
        let queued = fleet.queue(of: key)
        let kept = PromptDrafts.key(draft, in: fleet)
        VStack(alignment: .leading, spacing: Space.p6) {
            if model.state == .archived {
                ComposerNote(text: "Archived. Sending a message brings it back.", symbol: "archivebox")
                    .padding(.horizontal, Space.p16)
            }
            // Held messages show in the transcript, above the failure that holds them.
            let queue = model.status == .needsLogin ? [] : model.waiting(in: model.listed(fleet.queue(of: key), activity: activity))
            if !queue.isEmpty {
                QueueTray(fleet: fleet, key: key, queue: queue, running: model.turn != nil)
            }
            // Not with a question pending: what is typed is its answer.
            if model.questions.isEmpty, let page = agentPage, let added = page.added {
                AgentPageLabel(name: added) { page.add(nil) }
            }
            ComposerBox(
                text: $text,
                images: $images,
                files: $files,
                placeholder: namesMachine ? model.composerHint(queued, activity: activity)
                    : model.agentHint(queued, activity: activity, name: fleet.agentName),
                tint: model.parent != nil ? Theme.child : nil,
                models: fleet.modelGroups(on: key.hostId, providers: model.provider.map { [$0] } ?? [],
                                          current: current, offersDefault: false),
                current: current,
                mode: model.mode,
                running: model.working(fleet.queue(of: key), activity: activity),
                choose: { choice in
                    guard let account else { return }
                    Task { await fleet.switchSession(key, to: account, model: choice.model) }
                },
                settings: [accountSection(accounts)] + (namesMachine ? [machineSection] : []),
                skills: fleet.skills(of: key),
                setMode: { mode in Task { await fleet.setMode(mode, of: key) } },
                send: send,
                stop: { Task { await fleet.interrupt(key) } }
            ) {
                if namesMachine {
                    FooterMenu(section: machineSection, text: handoffText ?? machine?.name ?? "Machine",
                               help: "Where it runs; pick another machine to hand it off there",
                               busy: handoffText != nil)
                }
                FooterMenu(section: accountSection(accounts), text: account.map(SettingsOption.title(of:)) ?? model.accountId ?? "")
                Spacer()
                if let branch = model.branch {
                    // Whole or not at all: the inspector's details name it too.
                    ViewThatFits(in: .horizontal) {
                        Label(branch, systemImage: "arrow.triangle.branch").lineLimit(1).fixedSize()
                        // An EmptyView contributes no candidate for ViewThatFits to select.
                        Color.clear.frame(width: 0, height: 0).accessibilityHidden(true)
                    }
                    .layoutPriority(-1)
                }
            }
            if let refusal = fleet.refusals[key] {
                Text(refusal).font(Theme.meta).foregroundStyle(Theme.failure).padding(.horizontal, Space.p16)
            }
        }
        // An answer names no page, so its attach menu offers none.
        .environment(\.agentPage, model.questions.isEmpty ? agentPage : nil)
        .onAppear {
            if let content = drafts.load(kept) {
                show(content)
            } else if kept == PromptDrafts.agentKey {
                // Sent from the agent's chat over a page while this was out of sight.
                show(.init(text: "", images: []))
            }
            takeWords(for: kept)
        }
        // The lists may tell which session is the agent's only after this opened.
        .onChange(of: kept) { old, now in
            show(drafts.carry(.init(text: text, images: images, files: files), from: old, to: now))
            takeWords(for: now)
        }
        .onDisappear { drafts.composer(composerId, of: kept, add: nil) }
        // Not read here: a keystroke then runs only what shows the text, not this body.
        .background {
            DraftKeeper(text: $text, images: $images, files: $files, comments: passageComments, drafts: drafts,
                        key: kept)
        }
    }

    /// Words said to the agent that could not be sent go to the end of what is typed here.
    private func takeWords(for kept: String) {
        drafts.composer(composerId, of: kept) { words, instead, added in
            text = PromptDrafts.putting(PromptText.marking(words, images: added.count, after: images.count), to: text, instead: instead)
            images += added
        }
    }

    private func show(_ content: PromptDrafts.Content) {
        text = content.text
        images = content.herderImages
        files = content.promptFiles
    }

    /// The machine's accounts, the session's provider's first; picking one moves the session to
    /// it, onto another provider's default model when it is another provider's, as the model
    /// button then shows.
    private func accountSection(_ accounts: [Account]) -> SettingsSection {
        let ordered = accounts.filter { $0.provider == model.provider } + accounts.filter { $0.provider != model.provider }
        return SettingsSection.accounts(ordered, current: model.accountId) { id in
            guard let other = accounts.first(where: { $0.accountId == id }) else { return }
            Task { await fleet.switchSession(key, to: other, model: "") }
        }
    }

    /// The machines; picking another hands the session off to it.
    private var machineSection: SettingsSection {
        fleet.machineSection(for: key, provider: model.provider, forkable: forkable, handOff: handOff)
    }

    /// "Handing off to …" while the session is being handed off.
    private var handoffText: String? {
        guard let target = fleet.handoffs[key] else { return nil }
        if target == key.hostId { return "Forking…" }
        return "Handing off to \(fleet.machines.first { $0.hostId == target }?.name ?? target)…"
    }

    /// A child session stays with its parent; a session forks once it has loaded.
    private var forkable: Bool { model.loaded && model.parent == nil }

    private func send() {
        var text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let (images, files) = (images, files)
        guard !text.isEmpty || !images.isEmpty || !files.isEmpty else { return }
        if model.questions.isEmpty, let agentPage {
            let told = AgentPage.adding(agentPage.added, to: text)
            // For one message: the next names a page only if the person adds it again.
            if told != text { agentPage.add(nil) }
            text = told
        }
        let prompt = text
        self.text = ""
        self.images = []
        self.files = []
        drafts.save(PromptDrafts.Content(text: "", images: []), for: PromptDrafts.key(draft, in: fleet))
        if model.state == .archived {
            Task { await fleet.unarchiveAndSubmit(prompt, images: images, files: files, to: key) }
        } else {
            Task { await fleet.submit(prompt, images: images, files: files, to: key) }
        }
    }
}

/// How often each session's composer ran its body: what a keystroke costs, counted, so a test
/// holds it down on any machine.
@MainActor enum ComposerRuns {
    static var bodies: [SessionKey: Int] = [:]
}

/// Keeps the composer's draft a moment after the last keystroke, and at once on leaving or quitting.
private struct DraftKeeper: View {
    @Binding var text: String
    @Binding var images: [Herder.Image]
    @Binding var files: [PromptFile]
    let comments: PassageComments?
    let drafts: PromptDrafts
    let key: String

    var body: some View {
        Color.clear
            .task(id: content) {
                guard (try? await Task.sleep(for: .milliseconds(300))) != nil else { return }
                drafts.save(content, for: key)
            }
            .onDisappear { drafts.save(content, for: key) }
            #if os(macOS)
            .onReceive(NotificationCenter.default.publisher(for: NSApplication.willTerminateNotification)) { _ in
                drafts.save(content, for: key)
            }
            #endif
    }

    private var content: PromptDrafts.Content {
        PromptDrafts.Content(text: text, images: images, files: files, comments: comments?.items ?? [])
    }
}

/// The amber "Needs sign-in" chip on the status line of a session whose account is signed out.
struct NeedsSignInChip: View {
    var body: some View {
        Badge("Needs sign-in", symbol: "exclamationmark.circle.fill", tone: .warning)
            .accessibilityIdentifier("needs-sign-in")
    }
}

/// A line above the composer saying why it is held or limited: archived, out of reach,
/// read-only.
private struct ComposerNote: View {
    let text: String
    let symbol: String

    var body: some View {
        Label(text, systemImage: symbol)
            .font(Theme.meta)
            .foregroundStyle(Theme.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A new session's empty chat: what it asks, the prompt box with the model and permissions
/// preselected, and where it runs under it; the first message creates the session. With a
/// connected hub, a project's draft runs on Best machine (`BestMachine`) unless another machine is
/// picked: it then says why
/// its request waits, with Cancel, or where it starts, and opens the session once placed.
// screen: draft-session
struct DraftSessionView: View {
    let fleet: Fleet
    let draft: Draft
    let created: (SessionKey) -> Void
    /// Moves the draft to another project, picked from its heading.
    let moved: (Draft) -> Void
    /// Where the prompt goes as it is typed, for the draft's card in the list beside it.
    var typed: Binding<TypedPrompt>?
    var drafts: PromptDrafts = .shared
    @State private var hostId: HostId = ""
    /// The provider and model it starts on; picking another provider's model switches to it.
    @State private var choice = ModelCatalog.Choice(provider: "", model: "")
    /// The account picked in the menu; while it is not the provider's on this machine, the
    /// default account starts the session.
    @State private var accountId: AccountId?
    @State private var mode: PermissionMode = .fullAccess
    @State private var text = ""
    @State private var images: [Herder.Image] = []
    @State private var files: [PromptFile] = []
    @State private var error: String?
    /// What the machine lacks that the start failed on, said plainly in place of `error`, with
    /// the machine's own words behind Details.
    @State private var need: (what: HostNeed, words: String)?
    @State private var details: Toast?
    /// The first message while the session is being created.
    @State private var starting: String?
    /// The fleet's start of the session, followed while this view is open.
    @State private var sent: Task<Result<SessionKey, any Error>, Never>?
    @State private var picking = false
    /// The hub picks the machine, the default for a project's draft while a hub is connected;
    /// `hostId` still sets the menus' defaults.
    @State private var best = true
    /// On the best machine, the request once the hub took it, as its `placements` last said.
    @State private var placement: Placement?
    /// The hub's id for a request it has not listed yet, as when it is away.
    @State private var awaited: PlacementId?
    /// A request for the best machine is on its way to the hub, or waits there.
    @State private var placing = false
    /// That request until the hub answers it, followed while this view is open.
    @State private var request: Task<Result<Placement, any Error>, Never>?
    /// The heading's sizes, which follow the reader's text size.
    @ScaledMetric(relativeTo: .title) private var headingSize: CGFloat = 24
    @ScaledMetric(relativeTo: .title) private var wideHeadingSize: CGFloat = 30
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    /// A phone's width: the chat sits closer to the edges and the footer says less.
    private var compact: Bool { sizeClass == .compact }
    #else
    private let compact = false
    #endif

    private var machine: Machine? { fleet.machines.first { $0.hostId == hostId } }
    /// The hub that would place it on the best machine: a project's draft only.
    private var hub: Machine? { draft.projectId == nil ? nil : BestMachine.hub(in: fleet.machines) }
    private var onBest: Bool { best && hub != nil }
    /// Machines the draft can run on: every connected one that is not a hub. One without the
    /// project clones it on start (`Fleet.start`), so a machine just added runs it right away;
    /// `blocker` says when it cannot.
    private var machines: [Machine] {
        fleet.machines.filter { $0.connection == .connected && $0.hosts.isEmpty }
    }
    /// Why the draft cannot start on `machine`, which lacks its project: only a project with a
    /// remote is cloned, and only by the machine's owners. A path or a chat starts anywhere.
    private func blocker(_ machine: Machine) -> String? {
        guard let projectId = draft.projectId, !machine.projects.contains(where: { $0.projectId == projectId })
        else { return nil }
        if ProjectReach(projectId: projectId, machines: fleet.machines).remote == nil { return "No clone" }
        return machine.role == .owner ? nil : "Owner only"
    }
    /// The account the session starts on.
    private var account: Account? {
        machine?.accounts.first { $0.accountId == accountId && $0.provider == choice.provider }
            ?? fleet.defaultAccount(on: hostId, projectId: draft.projectId, provider: choice.provider)
    }
    private var place: String {
        fleet.machines.lazy.flatMap(\.projects).first { $0.projectId == draft.projectId }?.name
            ?? draft.repo.map { URL(fileURLWithPath: $0).lastPathComponent } ?? ""
    }

    var body: some View {
        VStack(spacing: 28) {
            Spacer()
            if let starting {
                VStack(alignment: .trailing, spacing: 10) {
                    if !starting.isEmpty {
                        Text(starting)
                            .foregroundStyle(Theme.onBubble)
                            .padding(.horizontal, 14).padding(.vertical, 10)
                            .background(Theme.bubble, in: .rect(cornerRadius: 18))
                    }
                    if placing {
                        placementStatus
                    } else {
                        HStack(spacing: 8) {
                            ProgressView().controlSize(.small).tint(Theme.secondary)
                            Text("Starting a session on \(machine?.name ?? "the machine")…").foregroundStyle(Theme.secondary)
                        }
                        .font(.footnote)
                    }
                }
                .frame(maxWidth: 760, alignment: .trailing)
                .frame(maxWidth: .infinity, alignment: .trailing)
                .transition(.asymmetric(
                    insertion: .offset(y: 40).combined(with: .opacity).animation(.smooth(duration: 0.35).delay(0.25)),
                    removal: .opacity
                ))
            } else {
                heading.transition(.opacity)
            }
            // Always present, so on send it slides down to where the session's composer sits.
            ComposerBox(
                text: $text,
                images: $images,
                files: $files,
                placeholder: draft.isChat ? "Ask anything" : "Ask for changes, or describe what to build",
                models: fleet.modelGroups(on: hostId, providers: fleet.providers(on: hostId), current: choice,
                                          offersDefault: true),
                current: choice,
                mode: mode,
                running: false,
                choose: { choice = $0 },
                settings: [accountSection, machineSection],
                skills: fleet.draftSkills(on: hostId, account: account?.accountId),
                setMode: { mode = $0 },
                send: start,
                stop: {},
                draftKey: draft.key
            ) {
                FooterMenu(section: machineSection, text: onBest ? "Best machine" : machine?.name ?? "", help: "Where it runs")
                FooterMenu(section: accountSection,
                           text: onBest ? "Any \(ModelCatalog.providerName(choice.provider)) account"
                               : account.map(SettingsOption.title(of:)) ?? "No account",
                           help: onBest ? "The machine picked starts it on one of its accounts" : "The account it signs in with")
                // A chat works in a folder of its own, with nothing to branch from.
                if !draft.isChat {
                    Label("New worktree", systemImage: "folder.badge.plus").lineLimit(1).fixedSize()
                }
                Spacer()
                // Where it branches from goes without saying on a phone, which has no room for it.
                if !compact && !draft.isChat {
                    Label("From the default branch", systemImage: "arrow.triangle.branch").lineLimit(1)
                }
            }
            .frame(maxWidth: 760)
            .disabled(starting != nil)
            if let need, let machine {
                let title = need.what.title(on: machine.name, project: true)
                Callout(tone: .warning, title: title,
                        message: need.what.fix(on: machine.name, asked: fleet.developerToolsAsked.contains(machine.hostId))) {
                    HostNeedFix(fleet: fleet, machine: machine, need: need.what)
                    Button("Details") { details = Toast(text: title, detail: need.words, failed: true) }
                        .buttonStyle(.secondary)
                }
                .frame(maxWidth: 760)
            } else if let error {
                Text(error).font(.footnote).foregroundStyle(Theme.failure)
            }
            if starting == nil {
                Spacer()
            }
        }
        .padding(.horizontal, compact ? 12 : 24)
        .padding(.bottom, starting == nil ? 0 : 10)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(.ground)
        .sheet(item: $details) { ToastDetails(toast: $0) }
        // The need was the machine's the start failed on.
        .onChange(of: hostId) { need = nil }
        .onAppear {
            // Back from the project picker, which a phone pushes over it: it shows as it was.
            guard hostId.isEmpty else { return }
            let kept = drafts.load(draft.key)
            // The machine picked since the draft was opened, as when a page covered it.
            hostId = kept?.draft?.hostId ?? draft.hostId
            choice = fleet.draftChoice(on: hostId, projectId: draft.projectId)
            mode = fleet.machines.first { $0.hostId == hostId }?.projects
                .first { $0.projectId == draft.projectId }?.defaultPermissionMode ?? ModePreference.mode(for: draft)
            if let kept {
                text = kept.text
                images = kept.herderImages
                files = kept.promptFiles
                if let choices = kept.choices { take(choices) }
            }
            pickUp()
        }
        // The hub's placements carry the request on, to the session once placed.
        // They can come after the draft opened, as on a launch.
        .onChange(of: hub?.placements ?? []) {
            if starting == nil { pickUp() }
            follow()
        }
        // What was sent came back to the draft: the hub refused it, or has it no more.
        .onChange(of: drafts.returned[draft.key]) { returned() }
        // Kept a moment after the last keystroke, and at once on leaving; not while the
        // session is starting, so a sent prompt is not kept again.
        .task(id: draftContent) {
            guard starting == nil else { return }
            // At once while a sent prompt may come back: it is put before what is kept here.
            if !drafts.holdsAny(from: draft.key) {
                guard (try? await Task.sleep(for: .milliseconds(300))) != nil else { return }
            }
            drafts.save(draftContent, for: draft.key)
        }
        .onChange(of: text, initial: true) { typed?.wrappedValue = TypedPrompt(key: draft.key, text: text) }
        #if os(macOS)
        // Quitting does not wait for the moment after the last keystroke, nor closes the view.
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.willTerminateNotification)) { _ in keep() }
        #endif
        // A machine's accounts can come after the draft opens: a hub's logins do once the
        // machine has fetched them from its hub, so a machine just set up has none at first.
        // A draft with no provider yet, or one the machine has no account of now, takes the
        // machine's default as they come.
        .onChange(of: fleet.providers(on: hostId)) {
            if !hostId.isEmpty { choice = fleet.draftChoice(choice, movedTo: hostId, projectId: draft.projectId) }
        }
        // Cancelled on leaving: the session then starts without pulling you back to it.
        .task(id: sent) {
            if let sent { await follow(sent) }
        }
        .task(id: request) {
            if let request { await follow(request) }
        }
        .onDisappear { keep() }
        // A phone shows the draft full screen; the picker pushes there rather than open over it.
        .sheet(isPresented: Binding(get: { picking && !compact }, set: { picking = $0 })) {
            ProjectPicker(fleet: fleet, newProject: false, picked: move(to:))
        }
        #if os(iOS)
        .navigationDestination(isPresented: Binding(get: { picking && compact }, set: { picking = $0 })) {
            ProjectPicker(fleet: fleet, newProject: false, picked: move(to:))
        }
        #endif
    }

    /// What it asks, with where it runs as a button that picks another project; a chat just
    /// asks, as it runs in no project.
    @ViewBuilder private var heading: some View {
        let font = Font.system(size: compact ? headingSize : wideHeadingSize, weight: .medium)
        if draft.isChat {
            Text("Ask anything").font(font).foregroundStyle(Theme.text)
        } else {
            projectHeading(font)
        }
    }

    private func projectHeading(_ font: Font) -> some View {
        let project = Button { picking = true } label: {
            HStack(spacing: 8) {
                ProjectIcon(projectId: draft.projectId ?? draft.repo, name: place,
                            image: fleet.projectIcon(draft.projectId), size: compact ? headingSize : wideHeadingSize)
                Text(onBest ? place : "\(machine?.name ?? "")/\(place)").lineLimit(1).truncationMode(.middle)
                SwiftUI.Image(systemName: "chevron.down").font(.system(size: (compact ? headingSize : wideHeadingSize) / 2, weight: .bold))
                    .foregroundStyle(Theme.secondary)
            }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .help("Start in another project")
        .accessibilityIdentifier("draft-project")
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 10) {
                Text("What should we build in")
                HStack(spacing: 2) { project; Text("?") }
            }
            VStack(spacing: 6) {
                Text("What should we build in")
                HStack(spacing: 2) { project; Text("?") }
            }
        }
        .font(font)
        .foregroundStyle(Theme.text)
    }

    /// Moves to the picked project, taking the prompt along; the draft left behind is forgotten.
    private func move(to picked: Draft) {
        guard picked.place != draft.place else { return }
        drafts.move(PromptDrafts.Content(text: text, images: images, files: files, draft: picked, choices: choices),
                    from: draft.key, to: picked.key)
        // Emptied, so leaving this draft does not keep the prompt here again.
        text = ""
        images = []
        files = []
        moved(picked)
    }

    private var draftContent: PromptDrafts.Content {
        PromptDrafts.Content(text: text, images: images, files: files, draft: target, choices: choices)
    }

    /// Keeps what is written; not while the session is starting, so a sent prompt is not kept
    /// again.
    private func keep() {
        if starting == nil { drafts.save(draftContent, for: draft.key) }
    }

    /// The draft on the machine picked, for its card in the lists.
    private var target: Draft {
        var target = draft
        target.hostId = hostId
        return target
    }

    private var choices: PromptDrafts.Content.Choices {
        .init(best: best, provider: choice.provider, model: choice.model, accountId: accountId,
              mode: ModePreference.name(mode))
    }

    /// Picks what was picked when the draft was kept. A provider the machine has no account of
    /// now gives way to its default, though not before its accounts are known.
    private func take(_ choices: PromptDrafts.Content.Choices) {
        best = choices.best
        choice = ModelCatalog.Choice(provider: choices.provider, model: choices.model)
        if !fleet.providers(on: hostId).isEmpty {
            choice = fleet.draftChoice(choice, movedTo: hostId, projectId: draft.projectId)
        }
        accountId = choices.accountId
        mode = ModePreference.mode(named: choices.mode)
    }

    /// Every account on the machine, of each provider; picking another provider's account
    /// switches to that provider's default model.
    private var accountSection: SettingsSection {
        let accounts = machine?.accounts ?? []
        return SettingsSection.accounts(accounts, current: account?.accountId) { id in
            guard let picked = accounts.first(where: { $0.accountId == id }) else { return }
            accountId = id
            if picked.provider != choice.provider {
                choice = .init(provider: picked.provider, model: ModelCatalog.defaultModel(picked.provider))
            }
        }
    }

    /// The machines it can start on; picking one moves the draft there.
    private var machineSection: SettingsSection {
        let machineOptions = SettingsOption.machines(machines, current: onBest ? "" : hostId, unavailable: blocker).map { option in
            guard option.unavailable == nil, let projectId = draft.projectId,
                  let machine = machines.first(where: { $0.hostId == option.id }),
                  !machine.projects.contains(where: { $0.projectId == projectId }) else { return option }
            var option = option
            option.detail = "Clones it first"
            return option
        }
        // A project's session can leave the machine to its hub.
        let options = (hub.map { hub in
            [SettingsOption(id: BestMachine.optionId, title: "Best machine", detail: BestMachine.detail, current: onBest)]
        } ?? []) + machineOptions
        return SettingsSection(kind: .machine, options: options) { id in
            guard id != BestMachine.optionId else {
                best = true
                return
            }
            best = false
            hostId = id
            if draft.projectId != nil || draft.isChat { MachinePreference.remember(id, for: draft.place) }
            choice = fleet.draftChoice(choice, movedTo: id, projectId: draft.projectId)
        }
    }

    /// Hands the prompt to the fleet, which starts the session in the background; this view
    /// shows it starting while it stays open, and any other can be opened meanwhile.
    private func start() {
        let prompt = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !prompt.isEmpty || !images.isEmpty || !files.isEmpty else { return }
        if onBest, let hub {
            return place(prompt, on: hub)
        }
        guard let account else {
            need = nil
            error = Fleet.noAccount(on: machine?.name ?? "This machine", provider: choice.provider)
            return
        }
        ModePreference.remember(mode, for: draft)
        if draft.projectId != nil || draft.isChat { MachinePreference.remember(hostId, for: draft.place) }
        // Held for the start before the draft goes, so it is on disk throughout.
        sent = fleet.start(target, accountId: account.accountId, model: choice.model, mode: mode, prompt: prompt,
                           images: images, files: files, choices: choices, drafts: drafts)
        drafts.save(PromptDrafts.Content(text: "", images: []), for: draft.key)
        withAnimation(.smooth(duration: 0.4)) {
            starting = prompt
            error = nil
            need = nil
            text = ""
            images = []
            files = []
        }
    }

    /// Why the request for the best machine waits, with Cancel, or where it starts.
    private var placementStatus: some View {
        let status = BestMachine.status(of: placement, in: fleet.machines)
        return HStack(spacing: 8) {
            if !status.waiting {
                ProgressView().controlSize(.small).tint(Theme.secondary)
            }
            Text(status.text).foregroundStyle(Theme.secondary).multilineTextAlignment(.trailing)
            if status.waiting {
                Button("Cancel") { Task { await cancelPlacement() } }
                    .buttonStyle(.secondary)
                    .accessibilityIdentifier("cancel-placement")
            }
        }
        .font(.footnote)
    }

    /// Asks the hub for the session on the best machine, with `prompt` and what is attached as
    /// its first message. The fleet puts them back in the draft on a refusal, which this says.
    private func place(_ prompt: String, on hub: Machine) {
        guard let projectId = draft.projectId else { return }
        guard (images.isEmpty && files.isEmpty) || BestMachine.takesAttachments(hub) else {
            need = nil
            error = "Update herder on \(hub.name) to send images and files to the best machine, or pick a machine."
            return
        }
        ModePreference.remember(mode, for: draft)
        let spec = PlacementSpec(projectId: projectId, provider: choice.provider,
                                 model: choice.model.isEmpty ? nil : choice.model,
                                 permissionMode: mode, needs: [], prompt: prompt.isEmpty ? nil : prompt,
                                 images: images, files: files)
        request = fleet.place(spec, from: target, on: hub.hostId, choices: choices, drafts: drafts)
        drafts.save(PromptDrafts.Content(text: "", images: []), for: draft.key)
        withAnimation(.smooth(duration: 0.4)) {
            placing = true
            placement = nil
            awaited = nil
            starting = prompt
            error = nil
            need = nil
            text = ""
            images = []
            files = []
        }
    }

    /// Takes in the hub's answer to the request, while this view is still open.
    private func follow(_ request: Task<Result<Placement, any Error>, Never>) async {
        let result = await request.value
        guard !Task.isCancelled else { return }
        self.request = nil
        switch result {
        case .success(let taken):
            placement = taken
            follow()
        case .failure(let refusal):
            takeBack()
            error = describe(refusal)
        }
    }

    /// Picks up the request for the best machine this draft was sent with, or follows from another
    /// of your devices, while its session is not there. One written in since shows that instead.
    private func pickUp() {
        guard draftContent.isEmpty, let mine = fleet.awaited(in: drafts).first(where: { $0.draft.key == draft.key })
        else { return }
        request = fleet.placing(from: draft.key, drafts: drafts)?.answer
        placement = mine.placement
        awaited = drafts.requests[mine.id]?.placement ?? BestMachine.followed(by: draft)
        starting = mine.prompt
        best = true
        placing = true
    }

    /// What a request was sent with came back to the draft: shown, unless this view follows
    /// another one still held; the draft has it for later.
    private func returned() {
        if request != nil { return }
        if let placement, drafts.request(of: placement.placementId) != nil { return }
        takeBack()
    }

    /// Shows the draft as it is kept, with what was sent put back in it, to send again.
    private func takeBack() {
        let kept = drafts.load(draft.key)
        withAnimation(.smooth(duration: 0.4)) {
            text = kept?.text ?? ""
            images = kept?.herderImages ?? []
            files = kept?.promptFiles ?? []
            // This view can have been made anew since it was sent, on the machine first picked.
            hostId = kept?.draft?.hostId ?? hostId
            if let choices = kept?.choices { take(choices) }
            starting = nil
            placement = nil
            awaited = nil
            placing = false
        }
    }

    /// Takes in where the request stands from the hub's `placements`; once placed, opens the
    /// session.
    private func follow() {
        if placement == nil, let awaited {
            placement = hub?.placements.first { $0.placementId == awaited }
        }
        guard let request = placement else { return }
        let latest = BestMachine.latest(request, in: fleet.machines)
        if latest != request { placement = latest }
        if let key = BestMachine.session(of: latest, in: fleet.machines) {
            placement = nil
            awaited = nil
            placing = false
            created(key)
        }
    }

    /// Stops waiting for a machine: what was sent comes back to send again.
    private func cancelPlacement() async {
        guard let request = placement, let hub else { return }
        do {
            guard try await fleet.cancelPlacement(request.placementId, on: hub.hostId) else { return }
            takeBack()
            error = nil
        } catch {
            self.error = describe(error)
        }
    }

    /// Opens the session once created, or takes the prompt back to send again, while this view
    /// is still open; once left, the fleet has the prompt put back and says why.
    private func follow(_ sent: Task<Result<SessionKey, any Error>, Never>) async {
        let result = await sent.value
        guard !Task.isCancelled else { return }
        switch result {
        case .success(let key):
            created(key)
        case .failure(let failure):
            let kept = drafts.load(draft.key)
            withAnimation(.smooth(duration: 0.4)) {
                starting = nil
                text = kept?.text ?? ""
                images = kept?.herderImages ?? []
                files = kept?.promptFiles ?? []
                need = HostNeed.of(failure, on: machine).map { (what: $0, words: describe(failure)) }
                error = describe(failure)
            }
        }
    }
}

/// The machine last picked for a new session in a project, or last started one in it on,
/// remembered on this device by `Draft.place`, per project and once for all chats, so one project's
/// machine does not carry over to another; its new sessions start there while it has the project.
enum MachinePreference {
    private static func key(_ projectId: String) -> String { "machine." + projectId }

    static func last(for projectId: String) -> HostId? {
        UserDefaults.standard.string(forKey: key(projectId))
    }

    static func remember(_ hostId: HostId, for projectId: String) {
        UserDefaults.standard.set(hostId, forKey: key(projectId))
    }
}

/// The permission mode new sessions of a project start in, remembered on this device; full
/// access until changed.
enum ModePreference {
    private static func key(_ draft: Draft) -> String { "mode." + draft.place }

    static func mode(for draft: Draft) -> PermissionMode {
        mode(named: UserDefaults.standard.string(forKey: key(draft)))
    }

    static func mode(named name: String?) -> PermissionMode {
        switch name {
        case "read_only": .readOnly
        case "ask": .ask
        case "auto_edit": .autoEdit
        default: .fullAccess
        }
    }

    static func remember(_ mode: PermissionMode, for draft: Draft) {
        UserDefaults.standard.set(name(mode), forKey: key(draft))
    }

    static func name(_ mode: PermissionMode) -> String {
        switch mode {
        case .readOnly: "read_only"
        case .ask: "ask"
        case .autoEdit: "auto_edit"
        case .fullAccess: "full_access"
        }
    }
}

/// The header's status line after the session's state: its project and machine, or that it
/// is being archived.
enum SessionHeading {
    /// The header's state while the session's host is out of reach.
    static let offline = "Offline"

    /// Whether the header says "Offline" for a session in `state`: while its host is out of
    /// reach, over what the host said last (a turn waiting for capacity, or running). A request
    /// that waits for the person still stands, its answer sent once the host is back, as does an
    /// archived or moved session.
    static func saysOffline(state: SessionState?, offline: Bool) -> Bool {
        offline && ![.needsYou, .archived, .moved].contains(state)
    }

    /// The transcript as shown: while the host is out of reach, without the agent at work or the
    /// wait for it to take a message, which the host can't say now. What was sent stays, each
    /// message saying it waits to send.
    static func transcript(_ blocks: [TranscriptBlock], offline: Bool) -> [TranscriptBlock] {
        guard offline else { return blocks }
        return blocks.filter {
            if case .working = $0 { return false }
            return true
        }
    }

    static func detail(project: String?, machine: String?, archiving: Bool) -> String {
        let parts = archiving ? ["Archiving…"] : [project, machine].compactMap { $0 }
        return parts.filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

/// The session's column: its content between the transcript's left edge and the composer's
/// right one, at every width, so the header and a child's banner line up with both.
enum SessionColumn {
    /// The transcript's widest column, and its margin in a narrower pane: a list pane's.
    static let transcript: CGFloat = 760
    static let transcriptMargin = Theme.paneMargin
    /// The composer's widest column, and its margin in a narrower pane.
    static let composer: CGFloat = 784
    static let composerMargin: CGFloat = 12

    /// How far in from a pane `width` wide the column's edges sit.
    static func insets(in width: CGFloat) -> (leading: CGFloat, trailing: CGFloat) {
        (max(transcriptMargin, (width - transcript) / 2), max(composerMargin, (width - composer) / 2))
    }
}

/// Lays its content out in the `SessionColumn` of the width it is offered.
struct SessionColumnLayout: Layout {
    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        guard let content = subviews.first else { return .zero }
        guard let width = proposal.width, width.isFinite else {
            let ideal = content.sizeThatFits(.unspecified)
            return CGSize(width: ideal.width + SessionColumn.transcriptMargin + SessionColumn.composerMargin,
                          height: ideal.height)
        }
        let insets = SessionColumn.insets(in: width)
        let height = content.sizeThatFits(ProposedViewSize(width: width - insets.leading - insets.trailing,
                                                           height: proposal.height)).height
        return CGSize(width: width, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let insets = SessionColumn.insets(in: bounds.width)
        subviews.first?.place(at: CGPoint(x: bounds.minX + insets.leading, y: bounds.minY), anchor: .topLeading,
                              proposal: ProposedViewSize(width: bounds.width - insets.leading - insets.trailing,
                                                         height: bounds.height))
    }
}

/// How a session's inspector shows: a pane beside the chat where there is room for both, else
/// a sheet over it, as a 300 point pane leaves a compact-width chat no room.
enum InspectorPresentation: Equatable {
    case pane, sheet

    init(compact: Bool) {
        self = compact ? .sheet : .pane
    }
}

/// What the session's agents wait on the user for, a compact card each above its own: an agent
/// it spawned asks the user, not it, and no one opens a child to find out it waits. Each card
/// names the agent and opens it, and answers in place. Many scroll, so the composer stays.
private struct ChildRequests: View {
    let fleet: Fleet
    let key: SessionKey
    let open: ((SessionKey) -> Void)?

    var body: some View {
        let requests = fleet.lists.requests(under: key)
        if !requests.isEmpty {
            ViewThatFits(in: .vertical) {
                cards(requests)
                ScrollView { cards(requests) }.frame(maxHeight: 420)
            }
        }
    }

    private func cards(_ requests: [PendingRequest]) -> some View {
        VStack(spacing: 8) {
            ForEach(requests) { request in
                RequestCard(request: request, fleet: fleet, open: open, compact: true)
                    .accessibilityIdentifier("child-request")
            }
        }
    }
}
