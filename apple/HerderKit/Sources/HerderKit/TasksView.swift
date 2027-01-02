import Herder
import SwiftUI

/// The board's view choices this device keeps.
enum TaskBoardView {
    /// Whether the board shows to-dos assigned to the person in Basecamp projects no herder
    /// project is linked to; off by default.
    static let unlinkedKey = "tasksShowUnlinked"

    static var showsUnlinked: Bool { UserDefaults.standard.bool(forKey: unlinkedKey) }
}

/// What the Tasks screens read together: the board's cards, the projects' areas and the
/// sessions the tasks name, as the hubs last listed them.
@MainActor struct TaskLookup {
    let fleet: Fleet
    let model: FleetTasks
    let hubs: [Machine]
    let cards: [BoardCard]
    /// The sessions of the fleet's lists, by id: a task's main session and its activity.
    let sessions: [SessionId: SessionSummary]

    /// `showsUnlinked`: whether the board shows to-dos from tracker projects no herder project
    /// is linked to, as this device chose (`TaskBoardView.unlinkedKey`).
    init(fleet: Fleet, model: FleetTasks, showsUnlinked: Bool = TaskBoardView.showsUnlinked) {
        self.fleet = fleet
        self.model = model
        hubs = fleet.knownTaskHubs
        let ids = hubs.map(\.hostId)
        let lists = fleet.lists
        var sessions: [SessionId: SessionSummary] = [:]
        for summary in lists.projects.flatMap(\.sessions) + lists.chats + lists.archivedChats {
            sessions[summary.key.sessionId] = summary
        }
        self.sessions = sessions
        cards = TaskBoard.cards(entries: model.entries(hubs: ids), items: model.tasks(hubs: ids), areas: model.areas,
                                asks: fleet.pendingAsks, showsUnlinked: showsUnlinked,
                                facts: model.facts(for:)) { sessions[$0]?.projectId }
    }

    func card(_ id: String) -> BoardCard? { cards.first { $0.id == id } }

    /// The projects a task or item is in, and those the fleet has, by name.
    var projects: [(id: ProjectId, name: String)] {
        var ids = Set(cards.compactMap(\.projectId))
        ids.formUnion(fleet.lists.projects.compactMap(\.projectId))
        return ids.map { ($0, fleet.projectName($0)) }
            .sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
    }

    /// Where `project`'s areas are kept: the first hub that lists any, else the first hub this
    /// device is on. Nil with no hub.
    func areaKey(_ project: ProjectId) -> AreaKey? {
        let keys = hubs.map { AreaKey(hub: $0.hostId, projectId: project) }
        return keys.first { !(model.areas[$0] ?? []).isEmpty } ?? keys.first
    }

    /// `project`'s areas, archived ones included, in their order.
    func areas(_ project: ProjectId?) -> [ProjectArea] {
        guard let project, let key = areaKey(project) else { return [] }
        return model.areas[key] ?? []
    }

    func areaName(_ id: AreaId?) -> String? {
        guard let id else { return nil }
        return model.areas.values.lazy.flatMap { $0 }.first { $0.areaId == id }?.name
    }

    func projectName(_ id: ProjectId?) -> String? { id.map(fleet.projectName) }

    /// What a card's live line says: what its session does now, what it waits on, or why its
    /// run failed.
    func activity(_ card: BoardCard) -> String? {
        switch card.source {
        case .task(let entry):
            let spec = entry.entry.spec
            let live = spec.sessions.compactMap { sessions[$0.sessionId] }.first { $0.state == .running }
            if let live, !live.activity.isEmpty { return live.activity }
            if spec.status == .blocked, let wait = spec.blockedOn { return CardWords.waitsOn(wait) }
            return nil
        case .item(let item):
            if item.task.state == .failed { return item.task.message.map(CardWords.oneLine) }
            guard let session = item.task.sessionId, let live = sessions[session], live.state == .running else { return nil }
            return live.activity.isEmpty ? nil : live.activity
        case .ask:
            return nil
        }
    }

    /// A card's pull request: its link and, when one of its sessions knows it, its state.
    func pullRequest(_ card: BoardCard) -> (url: String, state: PrState?)? {
        switch card.source {
        case .task(let entry):
            let spec = entry.entry.spec
            let urls = spec.prs + spec.evidence.compactMap { evidence -> String? in
                if case .pr(let url) = evidence { return url }
                return nil
            }
            guard let url = urls.last else { return nil }
            let known = spec.sessions.compactMap { sessions[$0.sessionId] }.flatMap(\.prs).first { $0.url == url }
            return (url, known?.state)
        case .item(let item):
            return item.task.prUrl.map { ($0, .open) }
        case .ask:
            return nil
        }
    }
}

/// Tasks (docs/specs/agent-todos.md, "Decided in P43.5"): the person's tasks on a board. On the
/// Mac and iPad, the columns Needs you, To do, Working, Checking and Done today side by side,
/// in lanes by area for one project and by project for All projects, with a project switcher,
/// the area bar, Lanes and search; a card opens its page over the board from the right. On
/// iPhone, a project switcher, the area chips, a Needs you row and one stage at a time.
// screen: tasks
struct TasksView: View {
    let fleet: Fleet
    var model = FleetTasks.shared
    /// Draws the iPhone's layout, for screenshots drawn on the Mac; nil to follow the device.
    var phone: Bool?
    /// Whether the page's header shows the offline hubs' note, so the board leaves it out.
    var noteInHeader = false
    @State private var project: ProjectId?
    @State private var area: AreaId?
    @State private var query = ""
    @State private var laneChoices = BoardLaneChoices.shared
    @State private var selected: String?
    @State private var showsAllDone = false
    @State private var stage = BoardColumn.toDo
    @State private var areasSheet: AreaKey?
    @State private var newArea: AreaKey?
    @State private var refusal: String?
    @AppStorage(TaskBoardView.unlinkedKey) private var showsUnlinked = false
    @FocusState private var boardFocused: Bool
    /// Cards move within it: a card that changes column or lane slides there.
    @Namespace private var cardSpace
    @State private var moves = BoardMoves()
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.pages) private var pages
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif

    init(fleet: Fleet, only: ProjectId? = nil, model: FleetTasks = .shared, phone: Bool? = nil,
         selected: String? = nil, stage: BoardColumn = .toDo, noteInHeader: Bool = false) {
        self.fleet = fleet
        self.model = model
        self.phone = phone
        self.noteInHeader = noteInHeader
        _project = State(initialValue: only)
        _selected = State(initialValue: selected)
        _stage = State(initialValue: stage)
    }

    private var compact: Bool {
        if let phone { return phone }
        #if os(iOS)
        return sizeClass == .compact
        #else
        return false
        #endif
    }

    /// How many cards are in Needs you, for the sidebar's and tab's badge: the tasks that need
    /// their person and the sessions' pending asks no task names.
    @MainActor static func needsYou(_ fleet: Fleet, model: FleetTasks = .shared) -> Int {
        TaskLookup(fleet: fleet, model: model).cards.filter { $0.column == .needsYou }.count
    }

    /// The header's live sentence, for the Mac's pane: of the project the board shows.
    @MainActor static func status(_ fleet: Fleet, model: FleetTasks = .shared,
                                  showsUnlinked: Bool = TaskBoardView.showsUnlinked) -> String {
        let lookup = TaskLookup(fleet: fleet, model: model, showsUnlinked: showsUnlinked)
        let project = BoardLaneChoices.shared.project
        return TaskBoard.status(TaskBoard(lookup.cards, projectId: project, areaId: nil, query: "").counts())
    }

    /// The header's quiet note on the hubs herder doesn't reach, `nil` while it reaches them all.
    @MainActor static func offlineNote(_ fleet: Fleet, model: FleetTasks = .shared) -> HeaderNote? {
        offlineNote(TaskLookup(fleet: fleet, model: model))
    }

    @MainActor private static func offlineNote(_ lookup: TaskLookup) -> HeaderNote? {
        TaskWords.offline(lookup.hubs.filter { $0.connection != .connected }.map { hub in
            (hub.name, lookup.model.answered(hubs: [hub.hostId]))
        })
    }

    var body: some View {
        let lookup = TaskLookup(fleet: fleet, model: model, showsUnlinked: showsUnlinked)
        let board = TaskBoard(lookup.cards, projectId: project, areaId: area, query: query, allDone: showsAllDone,
                              names: names(lookup))
        Group {
            if lookup.hubs.isEmpty {
                EmptyState(symbol: TaskWords.symbol, title: "Tasks need a hub",
                           message: "Your agent’s tasks, Basecamp to-dos and Jira issues come through a hub.")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if compact {
                phoneLayout(lookup, board)
            } else {
                macLayout(lookup, board)
            }
        }
        .background(.ground)
        .refreshable { await fleet.refreshTasks(model) }
        .pollsTasks(fleet, model)
        // A card the View menu hides takes its open page with it, so turning the toggle back
        // on doesn't reopen it.
        .onChange(of: showsUnlinked) {
            if let id = selected, TaskLookup(fleet: fleet, model: model, showsUnlinked: showsUnlinked).card(id) == nil {
                selected = nil
            }
        }
        .onChange(of: project, initial: true) { _, shown in
            area = nil
            laneChoices.project = shown
        }
        .sheet(item: $areasSheet) { key in
            AreasSheet(fleet: fleet, model: model, key: key)
        }
        .sheet(item: $newArea) { key in
            NewAreaSheet(model: model, key: key, send: fleet.taskSend)
        }
        .navigationTitle("Tasks")
        .accessibilityIdentifier("tasks")
    }

    // MARK: Shared

    /// Problems above the board: a refusal, a hub that couldn't list. An offline hub is a quiet
    /// note instead, in the header or beside the project menu (`offlineNote`).
    @ViewBuilder private func notices(_ lookup: TaskLookup) -> some View {
        if let refusal {
            Callout(tone: .danger, title: refusal) {
                Button("Dismiss") { self.refusal = nil }.buttonStyle(.secondary)
            }
        }
        ForEach(lookup.hubs, id: \.hostId) { hub in
            if hub.connection == .connected, let why = lookup.model.failure(hub: hub.hostId) {
                Callout(tone: .danger, title: "Couldn’t list the tasks on \(hub.name)", message: why) {
                    Button("Try again") { Task { await fleet.refreshTasks(model) } }.buttonStyle(.secondary)
                }
            }
        }
    }

    /// In place of the board while no hub has listed its tasks and none is reached: why it
    /// waits, which the header's note would only say on hover. `nil` otherwise.
    private func unreached(_ lookup: TaskLookup) -> EmptyState<EmptyView>? {
        guard !lookup.hubs.isEmpty, !model.answered(hubs: lookup.hubs.map(\.hostId)),
              !lookup.hubs.contains(where: { $0.connection == .connected }) else { return nil }
        if let only = lookup.hubs.first, lookup.hubs.count == 1 {
            return EmptyState(symbol: TaskWords.symbol, title: "\(only.name) is offline",
                              message: "Its tasks show once herder reaches it again.")
        }
        return EmptyState(symbol: TaskWords.symbol, title: "Your hubs are offline",
                          message: "Their tasks show once herder reaches them again.")
    }

    /// The project menu, then the offline hubs' note unless the header shows it; on iPhone,
    /// the View menu at its end.
    private func projectRow(_ lookup: TaskLookup) -> some View {
        HStack(spacing: Space.p8) {
            projectMenu(lookup)
            if !noteInHeader, let note = Self.offlineNote(lookup) {
                HeaderNoteView(note: note).lineLimit(1)
            }
            if compact {
                Spacer(minLength: Space.p8)
                viewMenu
            }
        }
    }

    /// The board's view choices: whether it shows to-dos from Basecamp projects no herder
    /// project is linked to.
    private var viewMenu: some View {
        MoreMenu(help: "View", symbol: "line.3.horizontal.decrease.circle") {
            Toggle("Show to-dos from unlinked Basecamp projects", isOn: $showsUnlinked)
        }
        .accessibilityIdentifier("tasks-view")
    }

    private func projectMenu(_ lookup: TaskLookup) -> some View {
        ValueMenu(title: "Project", selection: $project,
                  label: lookup.projectName(project) ?? "All projects") {
            Text("All projects").tag(ProjectId?.none)
            ForEach(lookup.projects, id: \.id) { project in
                Text(project.name).tag(Optional(project.id))
            }
        }
        .accessibilityIdentifier("tasks-project")
    }

    /// Lanes on or off, as chosen for the project shown.
    private var lanesOn: Binding<Bool> {
        Binding(get: { laneChoices.on(project) }, set: { laneChoices.set($0, for: project) })
    }

    private func laneKind(_ lookup: TaskLookup) -> BoardLanes {
        guard laneChoices.on(project) else { return .none }
        if project == nil { return .byProject }
        return lookup.areas(project).contains { !$0.archived } && area == nil ? .byArea : .none
    }

    /// The names a search finds a card by: its project's and its area's.
    private func names(_ lookup: TaskLookup) -> (BoardCard) -> [String] {
        { card in [lookup.projectName(card.projectId), lookup.areaName(card.areaId)].compactMap { $0 } }
    }

    /// The area bar: All areas and each area with its count, then, for owners, + Area and
    /// Manage areas. Only with one project.
    @ViewBuilder private func areaBar(_ lookup: TaskLookup, _ board: TaskBoard) -> some View {
        if let project, let key = lookup.areaKey(project) {
            let live = lookup.areas(project).filter { !$0.archived }
            let inProject = TaskBoard(lookup.cards, projectId: project, areaId: nil, query: query, names: names(lookup)).cards
            let counts = TaskBoard.areaCounts(inProject)
            let owner = fleet.owns(hub: key.hub)
            ScrollView(.horizontal) {
                HStack(spacing: Space.p4) {
                    AreaChip(title: "All areas", count: inProject.count, selected: area == nil) { area = nil }
                    ForEach(live, id: \.areaId) { item in
                        AreaChip(title: item.name, count: counts[item.areaId] ?? 0, selected: area == item.areaId) {
                            area = area == item.areaId ? nil : item.areaId
                        }
                    }
                    if owner {
                        Button("+ Area") { newArea = key }
                            .buttonStyle(.ghost).controlSize(.small)
                            .accessibilityIdentifier("tasks-add-area")
                    }
                    if !compact {
                        Button(owner ? "Manage areas" : "Areas") { areasSheet = key }
                            .buttonStyle(.ghost).controlSize(.small)
                    } else {
                        Button(owner ? "Manage" : "Areas") { pages.open(.taskAreas(.list(key))) }
                            .buttonStyle(.ghost).controlSize(.small)
                    }
                }
            }
            .scrollIndicators(.never)
        }
    }

    private func start(_ task: HubTask, projectId: ProjectId?) {
        Task {
            do {
                try await fleet.startTask(task, projectId: projectId, model: model)
                refusal = nil
            } catch {
                refusal = TaskWords.startError(title: task.task.title, why: describe(error))
            }
            await fleet.refreshTasks(model)
        }
    }

    /// What a card's quiet button does: Answer and Review open its page; Merge opens its page
    /// and its pull request.
    private func act(_ card: BoardCard, _ lookup: TaskLookup) {
        open(card)
        if case .readyToMerge(_, let pr)? = card.needsYou, let url = (pr ?? lookup.pullRequest(card)?.url).flatMap(URL.init(string:)) {
            openURL(url)
        }
    }

    @Environment(\.openURL) private var openURL

    private func open(_ card: BoardCard) {
        if case .ask(let ask) = card.source {
            fleet.open(ask)
        } else if compact {
            pages.open(.task(id: card.id))
        } else {
            withAnimation(Motion.standard) { selected = card.id }
            boardFocused = true
        }
    }

    /// `stage` is the one column shown, on iPhone; nil for every column.
    private func cardView(_ card: BoardCard, _ lookup: TaskLookup, lanes: BoardLanes,
                          stage: BoardColumn? = nil) -> some View {
        // It slides from where it was only when that place is on screen.
        let origin = moves.origins[card.id]
        let slides = origin.map { place in stage.map { place.hasSuffix("/\($0.rawValue)") } ?? true } ?? false
        return TaskCard(fleet: fleet, card: card,
                        place: CardWords.place(project: lookup.projectName(card.projectId), area: lookup.areaName(card.areaId),
                                               lanes: lanes, oneProject: project != nil),
                        activity: lookup.activity(card), pr: lookup.pullRequest(card),
                        selected: selected == card.id, projects: JobSheet.projects(fleet),
                        starting: card.item.map { model.starting.contains($0.id) } ?? false,
                        open: { open(card) }, act: { act(card, lookup) },
                        start: { projectId in if let item = card.item { start(item, projectId: projectId) } })
            .modifier(BoardCardMotion(id: card.id, space: cardSpace, moving: slides, reduceMotion: reduceMotion))
            .zIndex(origin != nil ? 1 : 0)
    }

    /// Notes where `lanes` puts each card, and returns the count of moves that animates the
    /// board: it goes up only when a card moved, not when what the board shows changed. Called
    /// from `body` on purpose: `BoardMoves` isn't observed, so noting doesn't draw again, and
    /// noting the same board twice counts no move.
    private func moveCount(_ lanes: [BoardLane], kind: BoardLanes) -> Int {
        moves.see(BoardPlaces(lanes), scope: BoardScope(project: project, area: area, query: query,
                                                        allDone: showsAllDone, lanes: kind))
    }

    // MARK: Mac

    private func macLayout(_ lookup: TaskLookup, _ board: TaskBoard) -> some View {
        let lanes = laneKind(lookup)
        let shownLanes = board.lanes(lanes, areas: lookup.areas(project), projectName: fleet.projectName)
        let counts = board.counts()
        let moved = moveCount(shownLanes, kind: lanes)
        return VStack(alignment: .leading, spacing: Space.p12) {
            HStack(spacing: Space.p8) {
                projectRow(lookup)
                Spacer(minLength: Space.p8)
                Picker("Lanes", selection: lanesOn) {
                    Text("No lanes").tag(false)
                    Text("Lanes").tag(true)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
                .help(project == nil ? "A lane per project" : "A lane per area")
                viewMenu
                SearchBox(text: $query).frame(width: 180)
            }
            areaBar(lookup, board)
            notices(lookup)
            if let offline = unreached(lookup) {
                offline.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if !model.answered(hubs: lookup.hubs.map(\.hostId)) {
                ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if lookup.cards.isEmpty {
                EmptyState(symbol: TaskWords.symbol, title: "No tasks yet",
                           message: "Ask your agent for something and its tasks show here, from To do to Done. Basecamp to-dos and Jira issues show in To do.")
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                MacBoard(lanes: shownLanes, lanesShown: lanes != .none, counts: counts, arrivals: moves.arrivals,
                         olderDone: board.olderDone.count, showsAllDone: $showsAllDone) { card in
                    cardView(card, lookup, lanes: lanes)
                }
                // Only the board animates, and only when a card moved: not the open task page,
                // and not a refresh that moves nothing.
                .animation(Motion.move(reduceMotion: reduceMotion), value: moved)
                .focusable()
                .focused($boardFocused)
                .focusEffectDisabled()
                .onKeyPress(keys: [.upArrow, .downArrow, .leftArrow, .rightArrow]) { press in
                    move(press.key, in: board.order(shownLanes)) ? .handled : .ignored
                }
            }
        }
        .padding(.horizontal, Theme.margin)
        .padding(.top, Space.p4)
        .padding(.bottom, Space.p16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .overlay(alignment: .trailing) {
            if let id = selected, let card = lookup.card(id), card.opensPage {
                TaskPage(fleet: fleet, model: model, id: id, close: {
                    withAnimation(Motion.standard) { selected = nil }
                })
                .frame(width: 440)
                .frame(maxHeight: .infinity)
                .layer(.sheet)
                .overlay(alignment: .leading) { Rectangle().fill(Theme.stroke).frame(width: 1) }
                .floating()
                .transition(.move(edge: .trailing))
                .onKeyPress(.escape) {
                    withAnimation(Motion.standard) { selected = nil }
                    return .handled
                }
            }
        }
        .onKeyPress(.escape) {
            guard selected != nil else { return .ignored }
            withAnimation(Motion.standard) { selected = nil }
            return .handled
        }
    }

    /// Moves the open card with an arrow key: up and down within its column, left and right to
    /// the next column that has cards. Opens the first card when none is open.
    private func move(_ key: KeyEquivalent, in columns: [[BoardCard]]) -> Bool {
        let ids = columns.map { $0.map(\.id) }
        guard let current = selected,
              let column = ids.firstIndex(where: { $0.contains(current) }),
              let row = ids[column].firstIndex(of: current) else {
            if let first = ids.first(where: { !$0.isEmpty })?.first {
                withAnimation(Motion.standard) { selected = first }
                return true
            }
            return false
        }
        var next: String?
        switch key {
        case .upArrow: next = row > 0 ? ids[column][row - 1] : nil
        case .downArrow: next = row + 1 < ids[column].count ? ids[column][row + 1] : nil
        case .leftArrow:
            next = ids[..<column].last(where: { !$0.isEmpty }).map { $0[min(row, $0.count - 1)] }
        case .rightArrow:
            next = ids[(column + 1)...].first(where: { !$0.isEmpty }).map { $0[min(row, $0.count - 1)] }
        default: break
        }
        guard let next else { return false }
        selected = next
        return true
    }

    // MARK: iPhone

    private func phoneLayout(_ lookup: TaskLookup, _ board: TaskBoard) -> some View {
        let lanes = laneKind(lookup)
        let shown = board.lanes(lanes, areas: lookup.areas(project), projectName: fleet.projectName)
        let counts = board.counts()
        let needsYou = counts[.needsYou] ?? 0
        let moved = moveCount(shown, kind: lanes)
        return ScrollView {
            VStack(alignment: .leading, spacing: Space.p16) {
                projectRow(lookup)
                areaBar(lookup, board)
                notices(lookup)
                if let offline = unreached(lookup) {
                    offline.frame(maxWidth: .infinity, minHeight: 240)
                } else if !model.answered(hubs: lookup.hubs.map(\.hostId)) {
                    ProgressView().controlSize(.small).frame(maxWidth: .infinity, minHeight: 160)
                } else if lookup.cards.isEmpty {
                    EmptyState(symbol: TaskWords.symbol, title: "No tasks yet",
                               message: "Ask your agent for something and its tasks show here, from To do to Done.")
                        .frame(maxWidth: .infinity, minHeight: 240)
                } else {
                    SettingsGroup {
                        Button { pages.open(.tasksNeedsYou(projectId: project)) } label: {
                            HStack(spacing: Space.p8) {
                                Text("Needs you").font(Theme.label).foregroundStyle(Theme.text)
                                Spacer(minLength: Space.p8)
                                if needsYou > 0 { CountBadge(count: needsYou) }
                                Image(systemName: "chevron.right").font(Theme.caption).foregroundStyle(Theme.tertiary)
                            }
                            .padding(.horizontal, Theme.cellPadding)
                            .frame(minHeight: Theme.rowHeight)
                            .contentShape(.rect)
                        }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("tasks-needs-you")
                    }
                    Picker("Stage", selection: $stage) {
                        ForEach(BoardColumn.stages) { column in
                            Text("\(column.short) \(counts[column] ?? 0)").tag(column)
                        }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    // A card that leaves the stage shown fades out and the cards under it
                    // close the gap.
                    VStack(alignment: .leading, spacing: Space.p16) {
                        stageList(shown, lookup: lookup, lanes: lanes, board: board)
                    }
                    .animation(Motion.move(reduceMotion: reduceMotion), value: moved)
                }
            }
            .padding(.horizontal, Theme.margin)
            .padding(.vertical, Space.p12)
        }
        // Swipe between the stages, as the control's segments.
        .simultaneousGesture(DragGesture(minimumDistance: 30).onEnded { drag in
            guard abs(drag.translation.width) > 2 * abs(drag.translation.height),
                  let index = BoardColumn.stages.firstIndex(of: stage) else { return }
            let next = index + (drag.translation.width < 0 ? 1 : -1)
            if BoardColumn.stages.indices.contains(next) {
                withAnimation(Motion.standard) { stage = BoardColumn.stages[next] }
            }
        })
    }

    @ViewBuilder private func stageList(_ lanes: [BoardLane], lookup: TaskLookup, lanes kind: BoardLanes,
                                        board: TaskBoard) -> some View {
        let shown = lanes.filter { !($0.cards[stage] ?? []).isEmpty }
        if shown.isEmpty {
            EmptyRow(text: "Nothing in \(stage.short)").surface()
        }
        ForEach(shown) { lane in
            VStack(alignment: .leading, spacing: Space.p8) {
                if !lane.title.isEmpty { SectionHeader(lane.title, count: lane.cards[stage]?.count) }
                ForEach(lane.cards[stage] ?? []) { card in cardView(card, lookup, lanes: kind, stage: stage) }
            }
            // A card moving to another lane passes over the lanes between.
            .zIndex(moves.arrivals.contains(BoardPlaces.place(lane: lane.id, column: stage)) ? 1 : 0)
        }
        if stage == .done {
            DoneLink(olderDone: board.olderDone.count, showsAllDone: $showsAllDone)
        }
    }
}

extension Fleet {
    /// Starts `task` on its hub; a refusal is thrown.
    func startTask(_ task: HubTask, projectId: ProjectId?, model: FleetTasks = .shared) async throws {
        try await model.start(task, projectId: projectId, send: taskSend)
    }
}

/// What the board shows, apart from the cards: a change of it draws the new board without
/// animating.
private struct BoardScope: Hashable {
    let project: ProjectId?
    let area: AreaId?
    let query: String
    let allDone: Bool
    let lanes: BoardLanes
}

/// A card's part in a move: it slides from its old place to its new one in `space`, or, under
/// Reduce Motion, fades out of one and into the other.
struct BoardCardMotion: ViewModifier {
    let id: String
    let space: Namespace.ID
    /// Whether this card is the one moving now.
    let moving: Bool
    let reduceMotion: Bool

    func body(content: Content) -> some View {
        if reduceMotion {
            content.transition(.opacity)
        } else {
            content.matchedGeometryEffect(id: id, in: space).transition(Self.transition(moving: moving))
        }
    }

    /// How a card comes and goes while sliding. The card moving arrives whole at its old place,
    /// over the copy leaving it, so nothing shows through on the way; every other card (one
    /// leaving for a stage the iPhone doesn't show or a folded lane, a lane unfolding, another
    /// stage swiped to) fades in and out.
    static func transition(moving: Bool) -> AnyTransition {
        moving ? .asymmetric(insertion: .identity, removal: .opacity) : .opacity
    }
}

/// The Mac's board: the columns' titles, then each lane's cards under them, or, without lanes,
/// each column's cards scrolling on their own. Done holds today's; "Show N more · All done"
/// under it adds the earlier ones.
private struct MacBoard<Card: View>: View {
    let lanes: [BoardLane]
    let lanesShown: Bool
    let counts: [BoardColumn: Int]
    /// Where the last move's cards went (`BoardPlaces.place`): drawn above their neighbours,
    /// so a card slides over the cards it passes rather than under them.
    let arrivals: Set<String>
    let olderDone: Int
    @Binding var showsAllDone: Bool
    @ViewBuilder let card: (BoardCard) -> Card
    @State private var folded: Set<String> = []

    var body: some View {
        GeometryReader { geometry in
            let gap = Space.p12
            let width = max(210, (geometry.size.width - gap * 4) / 5)
            ScrollView(.horizontal) {
                VStack(alignment: .leading, spacing: Space.p8) {
                    HStack(spacing: gap) {
                        ForEach(BoardColumn.allCases) { column in
                            ColumnTitle(column: column, count: counts[column] ?? 0).frame(width: width, alignment: .leading)
                        }
                    }
                    if lanesShown {
                        ScrollView(.vertical) {
                            VStack(alignment: .leading, spacing: Space.p16) {
                                ForEach(lanes) { lane in laneView(lane, width: width, gap: gap) }
                                HStack(spacing: gap) {
                                    ForEach(BoardColumn.allCases) { column in
                                        if column == .done {
                                            doneLink.frame(width: width, alignment: .leading)
                                        } else {
                                            Color.clear.frame(width: width, height: 0)
                                        }
                                    }
                                }
                            }
                            .padding(.bottom, Space.p16)
                        }
                    } else if let lane = lanes.first {
                        HStack(alignment: .top, spacing: gap) {
                            ForEach(BoardColumn.allCases) { column in
                                ScrollView(.vertical) {
                                    cell(lane, column).padding(.bottom, Space.p16)
                                }
                                // A card sliding in from another column shows on its way; the
                                // columns together still clip.
                                .scrollClipDisabled()
                                .frame(width: width)
                                .zIndex(raised(lane, column) ? 1 : 0)
                            }
                        }
                        .clipped()
                    }
                }
                .frame(minWidth: geometry.size.width, alignment: .leading)
            }
            .scrollIndicators(.automatic)
        }
    }

    private func raised(_ lane: BoardLane, _ column: BoardColumn) -> Bool {
        arrivals.contains(BoardPlaces.place(lane: lane.id, column: column))
    }

    private func laneView(_ lane: BoardLane, width: CGFloat, gap: CGFloat) -> some View {
        let open = !folded.contains(lane.id)
        return VStack(alignment: .leading, spacing: Space.p8) {
            Button {
                withAnimation(Motion.standard) {
                    if open { folded.insert(lane.id) } else { folded.remove(lane.id) }
                }
            } label: {
                HStack(spacing: Space.p6) {
                    Image(systemName: "chevron.right")
                        .font(Theme.caption)
                        .foregroundStyle(Theme.tertiary)
                        .rotationEffect(.degrees(open ? 90 : 0))
                    Text(lane.title).font(Theme.title).foregroundStyle(Theme.text)
                    Text("\(lane.count)").font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.tertiary)
                }
                .contentShape(.rect)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(lane.title), \(lane.count)")
            if open {
                HStack(alignment: .top, spacing: gap) {
                    ForEach(BoardColumn.allCases) { column in
                        cell(lane, column).frame(width: width, alignment: .top)
                            .zIndex(raised(lane, column) ? 1 : 0)
                    }
                }
            }
            Rectangle().fill(Theme.stroke).frame(height: 1)
        }
        .zIndex(BoardColumn.allCases.contains { raised(lane, $0) } ? 1 : 0)
    }

    @ViewBuilder private func cell(_ lane: BoardLane, _ column: BoardColumn) -> some View {
        let cards = lane.cards[column] ?? []
        VStack(alignment: .leading, spacing: Space.p8) {
            ForEach(cards) { card($0) }
            if column == .done && !lanesShown { doneLink }
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
    }

    @ViewBuilder private var doneLink: some View {
        DoneLink(olderDone: olderDone, showsAllDone: $showsAllDone)
    }
}

/// Lanes on or off for each project, and for All projects, while the app runs: on at first for
/// one project (a lane per area), off for All projects (on gives a lane per project). Also the
/// project the board shows, which the Mac's header counts.
@MainActor @Observable
final class BoardLaneChoices {
    static let shared = BoardLaneChoices()
    private var chosen: [String: Bool] = [:]
    /// The project the board shows, for the header's sentence.
    var project: ProjectId?

    func on(_ project: ProjectId?) -> Bool { chosen[project ?? ""] ?? (project != nil) }
    func set(_ on: Bool, for project: ProjectId?) { chosen[project ?? ""] = on }
}

/// Under Done: "Show N more · All done" adds the N done before today; "Only today" takes them
/// away again.
struct DoneLink: View {
    let olderDone: Int
    @Binding var showsAllDone: Bool

    var body: some View {
        if showsAllDone || olderDone > 0 {
            Button(showsAllDone ? "Only today" : "Show \(olderDone) more · All done") { showsAllDone.toggle() }
                .buttonStyle(.plain)
                .font(Theme.meta)
                .foregroundStyle(Theme.accent)
                .accessibilityIdentifier("tasks-all-done")
        }
    }
}

/// A column's title: its name and count; Needs you's count after the attention dot.
private struct ColumnTitle: View {
    let column: BoardColumn
    let count: Int

    var body: some View {
        HStack(spacing: Space.p6) {
            Text(column.title).font(Theme.title).foregroundStyle(Theme.text)
            if column == .needsYou {
                if count > 0 { CountBadge(count: count) }
            } else {
                Text("\(count)").font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.tertiary)
            }
        }
        .frame(minHeight: ControlHeight.md)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

/// An area of the area bar: its name and count; the one filtered to on a light fill.
private struct AreaChip: View {
    let title: String
    let count: Int
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: Space.p4) {
                Text(title).font(selected ? Theme.label : Theme.body).foregroundStyle(Theme.text)
                Text("\(count)").font(Theme.meta.monospacedDigit()).foregroundStyle(Theme.tertiary)
            }
            .padding(.horizontal, Space.p8)
            .frame(minHeight: ControlHeight.md)
            .background(selected ? Theme.selected : .clear, in: .capsule)
            .contentShape(.capsule)
            .hitTarget()
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("tasks-area-\(title)")
    }
}

/// The board's search field.
private struct SearchBox: View {
    @Binding var text: String

    var body: some View {
        HStack(spacing: Space.p6) {
            Image(systemName: "magnifyingglass").foregroundStyle(Theme.tertiary)
            TextField("Search", text: $text, prompt: Text("Search").foregroundStyle(Theme.tertiary))
                .textFieldStyle(.plain)
                .foregroundStyle(Theme.text)
            if !text.isEmpty {
                Button { text = "" } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(Theme.tertiary) }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Clear search")
            }
        }
        .font(Theme.body)
        .padding(.horizontal, Space.p8)
        .frame(height: ControlHeight.md)
        .surface(radius: Radius.sm, fill: Theme.field, border: Theme.strokeStrong)
        .accessibilityIdentifier("tasks-search")
    }
}

/// A card of the board: its title; for one with a session's pending ask, the ask's line and
/// its answer in place (`AskAnswers`); for one that needs its person, one line with the ask and
/// a small glyph (red only for failed checks) and one quiet button; else its project and area
/// (less what its lane says), what its session does now, and a foot with its checks, its pull
/// request and its tracker's mark. A tracker item not started says where it is new from and
/// has Start.
// screen: task-card
struct TaskCard: View {
    let fleet: Fleet
    let card: BoardCard
    let place: String
    let activity: String?
    let pr: (url: String, state: PrState?)?
    let selected: Bool
    let projects: [(id: ProjectId, name: String)]
    let starting: Bool
    let open: () -> Void
    let act: () -> Void
    let start: (ProjectId?) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: Space.p6) {
            Text(card.title).font(Theme.label).foregroundStyle(Theme.text)
                .lineLimit(3).fixedSize(horizontal: false, vertical: true)
            if let ask = card.ask {
                AskLine(ask: ask)
                if !place.isEmpty { placeLine }
                AskAnswers(fleet: fleet, ask: ask)
            } else if let needs = card.needsYou {
                let line = CardWords.needsYou(needs)
                HStack(alignment: .firstTextBaseline, spacing: Space.p6) {
                    Image(systemName: line.symbol).foregroundStyle(line.red ? Theme.failure : Theme.secondary)
                    Text(line.text).foregroundStyle(Theme.secondary).lineLimit(2)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .font(Theme.meta)
                if !place.isEmpty { placeLine }
                Button(line.action, action: act)
                    .buttonStyle(.secondary)
                    .controlSize(.small)
                    .accessibilityIdentifier("task-act-\(card.id)")
            } else {
                if card.isNew, let item = card.item {
                    HStack(spacing: Space.p6) {
                        Text(CardWords.new(item.task.task)).font(Theme.meta).foregroundStyle(Theme.secondary)
                        Spacer(minLength: 0)
                        TrackerMark(tracker: item.task.task.tracker)
                    }
                }
                if !place.isEmpty { placeLine }
                if let activity {
                    HStack(alignment: .firstTextBaseline, spacing: Space.p6) {
                        Circle().fill(card.item?.task.state == .failed ? Theme.failure : Theme.running).frame(width: 6, height: 6)
                        Text(activity).lineLimit(1)
                    }
                    .font(Theme.meta)
                    .foregroundStyle(Theme.secondary)
                }
                foot
                if card.startable, let item = card.item {
                    StartTaskButton(task: item, projects: projects, going: starting, start: start)
                }
            }
        }
        .padding(Space.p12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .surface(border: selected ? Theme.accent : Theme.stroke)
        .contentShape(.rect)
        .onTapGesture(perform: open)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier("task-card-\(card.id)")
    }

    private var placeLine: some View {
        Text(place).font(Theme.meta).foregroundStyle(Theme.tertiary).lineLimit(1)
    }

    @ViewBuilder private var foot: some View {
        if card.checks != nil || pr != nil || (card.tracker != nil && !card.isNew) {
            HStack(spacing: Space.p8) {
                if let checks = card.checks {
                    Label("\(checks.passed)/\(checks.total)", systemImage: "checkmark.circle")
                        .labelStyle(TightLabel())
                        .help("Checks: \(CardWords.passed(checks))")
                        .accessibilityLabel("Checks \(CardWords.passed(checks))")
                }
                if let pr {
                    Label(CardWords.pr(pr.state), systemImage: "arrow.triangle.pull").labelStyle(TightLabel())
                }
                Spacer(minLength: 0)
                if let tracker = card.tracker, !card.isNew { TrackerMark(tracker: tracker) }
            }
            .font(Theme.meta.monospacedDigit())
            .foregroundStyle(Theme.secondary)
        }
    }
}

/// A label with its icon close to its title.
private struct TightLabel: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: Space.p2) {
            configuration.icon.imageScale(.small)
            configuration.title
        }
    }
}

/// A tracker's small mark: its logo in the tertiary text colour, no tile.
struct TrackerMark: View {
    let tracker: Tracker

    var body: some View {
        Group {
            if let picture = IntegrationLogo.picture(tracker.integration.logo) {
                Image(decorative: picture, scale: 1).resizable().renderingMode(.template).scaledToFit()
            } else {
                Image(systemName: "link")
            }
        }
        .frame(width: 12, height: 12)
        .foregroundStyle(Theme.tertiary)
        .help("From \(tracker.name)")
        .accessibilityLabel("From \(tracker.name)")
    }
}

/// Needs you, on iPhone: the tasks that need their person, as cards.
// screen: tasks-needs-you
struct TasksNeedsYouPage: View {
    let fleet: Fleet
    var model = FleetTasks.shared
    let projectId: ProjectId?
    @Environment(\.pages) private var pages
    @Environment(\.openURL) private var openURL

    var body: some View {
        let lookup = TaskLookup(fleet: fleet, model: model)
        let cards = TaskBoard(lookup.cards, projectId: projectId, areaId: nil, query: "").column(.needsYou)
        ScrollView {
            VStack(alignment: .leading, spacing: Space.p8) {
                if cards.isEmpty {
                    EmptyState(symbol: "checkmark.circle", title: "Nothing needs you",
                               message: "A task that asks you something, or that only you can check, shows here.")
                        .frame(maxWidth: .infinity, minHeight: 240)
                }
                ForEach(cards) { card in
                    TaskCard(fleet: fleet, card: card,
                             place: CardWords.place(project: lookup.projectName(card.projectId),
                                                    area: lookup.areaName(card.areaId), lanes: .none,
                                                    oneProject: projectId != nil),
                             activity: nil, pr: nil, selected: false, projects: [], starting: false,
                             open: {
                                 if case .ask(let ask) = card.source { fleet.open(ask) } else { pages.open(.task(id: card.id)) }
                             },
                             act: {
                                 pages.open(.task(id: card.id))
                                 if case .readyToMerge(_, let pr)? = card.needsYou, let url = (pr ?? lookup.pullRequest(card)?.url).flatMap(URL.init(string:)) {
                                     openURL(url)
                                 }
                             },
                             start: { _ in })
                }
            }
            .padding(.horizontal, Theme.margin)
            .padding(.vertical, Space.p12)
        }
        .background(.ground)
        .navigationTitle("Needs you")
    }
}
