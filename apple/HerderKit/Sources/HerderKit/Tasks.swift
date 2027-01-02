import Herder
import SwiftUI

// Tasks (docs/specs/agent-todos.md, "Decided in P43.5"): the person's native tasks, which their
// agent keeps in its ledger, and the Basecamp to-dos and Jira issues no native task completes,
// on one board (`TaskBoard`, `TasksView`). This file is what the board reads and what it sends:
// every hub this device is on is asked with `list_ledger`, `list_tasks` and, for each project,
// `list_project_areas` when Tasks or a project's list shows, on pull to refresh, every 30
// seconds while either shows, and after anything the person does here.
//
// The person does not tick, drop or add a native task here: the agent owns it. They Start a
// tracker item (`start_task`), answer a question or send a task back from checking
// (`reply_to_task`), move a task to another area, and, as an owner of the hub, change a
// project's areas (`change_project_area`).

/// A tracker item as a hub listed it.
struct HubTask: Identifiable {
    let hub: HostId
    let task: TrackerTask
    var id: String { "\(hub)/\(task.task.tracker.slug)/\(task.task.taskId)" }
}

/// A native task as a hub listed it: an entry of the person's agent's ledger.
struct HubEntry: Identifiable {
    let hub: HostId
    let entry: LedgerEntry
    var id: String { "\(hub)/\(entry.entryId)" }
}

/// What the client core reads from a native task: its stage, its checks and what it needs from
/// its person (`task_stage`, `task_check_count`, `task_needs_you`).
struct TaskFacts {
    let stage: Herder.TaskStage?
    let checks: CheckCount
    let needsYou: Herder.NeedsYou?

    init(_ entry: LedgerEntry) {
        stage = taskStage(entry: entry)
        checks = taskCheckCount(entry: entry)
        needsYou = taskNeedsYou(entry: entry)
    }
}

/// A project's areas on one hub.
struct AreaKey: Hashable {
    let hub: HostId
    let projectId: ProjectId
}

/// How Tasks says things, the same words as the Linux app's `tasks.rs`.
enum TaskWords {
    /// How often the hubs are asked again while Tasks or a project's list shows.
    static let poll = Duration.seconds(30)
    /// Tasks' symbol, in the sidebar and the buttons that open it.
    static let symbol = "checklist"

    /// A tracker item's state word, and its dot's tone.
    static func state(_ state: Herder.TaskState) -> (text: String, tone: Tone) {
        switch state {
        case .new: ("New", .neutral)
        case .queued: ("Queued", .neutral)
        case .running: ("Working", .neutral)
        case .prOpen: ("PR open", .neutral)
        case .failed: ("Failed", .danger)
        case .closedInTracker: ("Closed in tracker", .neutral)
        }
    }

    /// Whether a tracker item has Start: not while its run waits or goes, which the hub refuses.
    static func startable(_ state: Herder.TaskState) -> Bool {
        state != .queued && state != .running
    }

    /// How many of the agent's tracker items of `projectId` are open: new, queued or running.
    static func openAgentTasks(_ tasks: [HubTask], projectId: ProjectId) -> Int {
        tasks.filter { task in
            task.task.section == .forTheAgent && task.task.projectId == projectId
                && [.new, .queued, .running].contains(task.task.state)
        }.count
    }

    /// A project's count, as its button says it: "3 agent tasks".
    static func count(_ count: Int) -> String {
        count == 1 ? "1 agent task" : "\(count) agent tasks"
    }

    /// `why` as a sentence: capitalised, with its full stop.
    static func sentence(_ why: String) -> String {
        var sentence = why.trimmingCharacters(in: .whitespacesAndNewlines)
        if let first = sentence.first {
            sentence = first.uppercased() + sentence.dropFirst()
        }
        if !(sentence.hasSuffix(".") || sentence.hasSuffix("!") || sentence.hasSuffix("?")) {
            sentence += "."
        }
        return sentence
    }

    /// Why a Start failed, in plain words: the hub's reason as a sentence after what failed.
    static func startError(title: String, why: String) -> String {
        "Couldn’t start “\(title)”. \(sentence(why))"
    }

    /// The quiet note for the hubs herder doesn't reach, each with whether it listed its tasks
    /// before: "devbox offline", or "2 hubs offline", with what that means for the board. `nil`
    /// while every hub is reached.
    static func offline(_ hubs: [(name: String, listed: Bool)]) -> HeaderNote? {
        guard let first = hubs.first else { return nil }
        func why(_ listed: Bool) -> String {
            listed ? "These are its tasks as it last listed them." : "Its tasks show once herder reaches it again."
        }
        if hubs.count == 1 {
            return HeaderNote(text: "\(first.name) offline", detail: "\(first.name) is offline. \(why(first.listed))")
        }
        let lines = hubs.map { "\($0.name) is offline. \(why($0.listed))" }
        return HeaderNote(text: "\(hubs.count) hubs offline", detail: lines.joined(separator: "\n"))
    }

    /// Why something the person did on a task failed: "Couldn’t send it back. …".
    static func failed(_ what: String, why: String) -> String {
        "Couldn’t \(what). \(sentence(why))"
    }
}

/// What every hub last listed, shared by Tasks and the projects' counts.
@MainActor @Observable
final class FleetTasks {
    typealias Send = @MainActor (HostId, CommandBody) async throws -> CommandResult

    static let shared = FleetTasks()

    /// What each hub last answered to `list_tasks`.
    private(set) var read: [HostId: Load<[TrackerTask]>] = [:]
    /// What each hub last answered to `list_ledger`: the person's native tasks.
    private(set) var ledger: [HostId: Load<[LedgerEntry]>] = [:] {
        didSet { facts = ledger.mapValues { load in
            guard case .loaded(let entries) = load else { return [:] }
            return Dictionary(entries.map { ($0.entryId, TaskFacts($0)) }, uniquingKeysWith: { a, _ in a })
        } }
    }
    /// What the client core read from each hub's tasks, by entry id, worked out once per list.
    private(set) var facts: [HostId: [LedgerEntryId: TaskFacts]] = [:]
    /// Each project's areas on each hub, archived ones included, in their order. A project a
    /// hub has no areas for, or that the hub is too old to keep them for, has none.
    private(set) var areas: [AreaKey: [ProjectArea]] = [:]
    /// The tracker items being started, by `HubTask.id`.
    private(set) var starting: Set<String> = []

    /// Every tracker item `hubs` last listed, in their order.
    func tasks(hubs: [HostId]) -> [HubTask] {
        hubs.flatMap { hub -> [HubTask] in
            guard case .loaded(let tasks)? = read[hub] else { return [] }
            return tasks.map { HubTask(hub: hub, task: $0) }
        }
    }

    /// Every native task `hubs` last listed, in their order.
    func entries(hubs: [HostId]) -> [HubEntry] {
        hubs.flatMap { hub -> [HubEntry] in
            guard case .loaded(let entries)? = ledger[hub] else { return [] }
            return entries.map { HubEntry(hub: hub, entry: $0) }
        }
    }

    /// What the client core reads from `entry`.
    func facts(for entry: HubEntry) -> TaskFacts {
        facts[entry.hub]?[entry.entry.entryId] ?? TaskFacts(entry.entry)
    }

    /// How many of the person's tasks on `hubs` need them, for the sidebar's and tab's badge.
    func needsYou(hubs: [HostId]) -> Int {
        hubs.reduce(0) { sum, hub in sum + (facts[hub]?.values.filter { $0.needsYou != nil }.count ?? 0) }
    }

    /// Whether any of `hubs` has answered yet, either list.
    func answered(hubs: [HostId]) -> Bool {
        hubs.contains { read[$0] != nil || ledger[$0] != nil }
    }

    /// Why a hub's lists failed, as one message; nil when neither did.
    func failure(hub: HostId) -> String? {
        var whys: [String] = []
        if case .failed(let why)? = ledger[hub] { whys.append(why) }
        if case .failed(let why)? = read[hub], !whys.contains(why) { whys.append(why) }
        return whys.isEmpty ? nil : whys.joined(separator: " ")
    }

    /// Asks each of `hubs` for the person's native tasks, its tracker items and the areas of
    /// `projects`. A hub too old for one of them has none; a failure to ask again keeps what it
    /// listed before.
    func refresh(hubs: [HostId], projects: [ProjectId], send: Send) async {
        for hub in hubs {
            ledger[hub] = await Self.list(ledger[hub]) {
                guard case .ledger(let entries) = try await send(hub, .listLedger) else {
                    throw HerderError.Local(detail: "the hub did not list its tasks")
                }
                return entries
            }
            read[hub] = await Self.list(read[hub]) {
                guard case .tasks(let tasks) = try await send(hub, .listTasks) else {
                    throw HerderError.Local(detail: "the hub did not list its tasks")
                }
                return tasks
            }
            for project in projects {
                guard case .projectAreas(_, let listed)? = try? await send(hub, .listProjectAreas(projectId: project)) else {
                    continue
                }
                areas[AreaKey(hub: hub, projectId: project)] = listed
            }
        }
    }

    /// What a hub answered to a list: what `ask` returned; none from a hub too old for it; on a
    /// failure, what it listed before, else the failure.
    private static func list<T>(_ before: Load<[T]>?, _ ask: () async throws -> [T]) async -> Load<[T]> {
        do {
            return .loaded(try await ask())
        } catch let error as HerderError where error.needsNewerHerder {
            return .loaded([])
        } catch {
            if case .loaded? = before { return before ?? .loaded([]) }
            return .failed(describe(error))
        }
    }

    /// Starts `task`, in `projectId` when its tracker project feeds none, and keeps the item the
    /// hub answers with; a refusal is thrown.
    func start(_ task: HubTask, projectId: ProjectId?, send: Send) async throws {
        starting.insert(task.id)
        defer { starting.remove(task.id) }
        let ref = task.task.task
        let answer = try await send(task.hub, .startTask(tracker: ref.tracker, taskId: ref.taskId, projectId: projectId))
        if case .task(let started) = answer, case .loaded(var tasks)? = read[task.hub],
           let index = tasks.firstIndex(where: { $0.task.tracker == ref.tracker && $0.task.taskId == ref.taskId }) {
            tasks[index] = started
            read[task.hub] = .loaded(tasks)
        }
    }

    /// Answers a task's question, or with `sendBack` sends a task in checking back to its agent
    /// with why; a refusal is thrown.
    func reply(_ entry: HubEntry, text: String, sendBack: Bool, send: Send) async throws {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let answer = try await send(entry.hub, .replyToTask(entryId: entry.entry.entryId, text: text, sendBack: sendBack))
        keep(answer, on: entry.hub)
    }

    /// Marks a task's answer read.
    func markSeen(_ entry: HubEntry, send: Send) async {
        if let answer = try? await send(entry.hub, .markTaskSeen(entryId: entry.entry.entryId)) {
            keep(answer, on: entry.hub)
        }
    }

    /// Moves a native task to `area`, or out of any area: the task read afresh from its hub,
    /// put back with only its area changed (`checks: true`, so the hub keeps what checkers
    /// found). A refusal is thrown.
    func move(_ entry: HubEntry, to area: AreaId?, send: Send) async throws {
        guard case .ledger(let entries) = try await send(entry.hub, .listLedger) else {
            throw HerderError.Local(detail: "the hub did not list its tasks")
        }
        ledger[entry.hub] = .loaded(entries)
        guard let fresh = entries.first(where: { $0.entryId == entry.entry.entryId }) else {
            throw HerderError.Local(detail: "the task is gone")
        }
        var spec = fresh.spec
        spec.area = area
        spec.tasks = true
        spec.checks = true
        let answer = try await send(entry.hub, .putLedgerEntry(entryId: entry.entry.entryId, entry: spec))
        keep(answer, on: entry.hub)
    }

    /// Changes a project's areas on `hub`, as one of its owners, and keeps the areas the hub
    /// answers with; a refusal is thrown.
    func change(_ key: AreaKey, _ change: ProjectAreaChange, send: Send) async throws {
        let answer = try await send(key.hub, .changeProjectArea(projectId: key.projectId, change: change))
        if case .projectAreas(_, let listed) = answer { areas[key] = listed }
    }

    /// Keeps a task a hub answered with in place of the one listed.
    private func keep(_ answer: CommandResult, on hub: HostId) {
        guard case .ledgerEntry(let changed) = answer, case .loaded(var entries)? = ledger[hub] else { return }
        if let index = entries.firstIndex(where: { $0.entryId == changed.entryId }) {
            entries[index] = changed
        } else {
            entries.append(changed)
        }
        ledger[hub] = .loaded(entries)
    }

    /// Sets what the hubs listed, for tests and screenshots.
    func setForTesting(hub: HostId, entries: [LedgerEntry], tasks: [TrackerTask],
                       areas: [ProjectId: [ProjectArea]] = [:]) {
        ledger[hub] = .loaded(entries)
        read[hub] = .loaded(tasks)
        for (project, listed) in areas { self.areas[AreaKey(hub: hub, projectId: project)] = listed }
    }
}

extension Fleet {
    /// The hubs Tasks reads: those this device is on, connected or not, so a hub that drops
    /// keeps showing what it last listed.
    var knownTaskHubs: [Machine] {
        machines.filter { $0.isHub && $0.role != nil }
    }

    /// The hubs Tasks asks: those this device is on, connected.
    var taskHubs: [Machine] {
        knownTaskHubs.filter { $0.connection == .connected }
    }

    /// Every tracker item the hubs last listed.
    var trackerTasks: [HubTask] {
        FleetTasks.shared.tasks(hubs: taskHubs.map(\.hostId))
    }

    /// Whether this device owns `hub`, so may change its projects' areas.
    func owns(hub: HostId) -> Bool {
        machines.first { $0.hostId == hub }?.role == .owner
    }

    /// Asks the hubs for the person's tasks, their tracker items and their projects' areas.
    func refreshTasks(_ model: FleetTasks = .shared) async {
        let client = client
        let projects = lists.projects.compactMap(\.projectId)
        await model.refresh(hubs: taskHubs.map(\.hostId), projects: projects) { hub, command in
            try await client.send(hostId: hub, command: command)
        }
    }

    /// Sends `command` to `hub`, for `FleetTasks`.
    var taskSend: FleetTasks.Send {
        let client = client
        return { hub, command in try await client.send(hostId: hub, command: command) }
    }
}

extension View {
    /// Asks the hubs for their tasks now and every 30 seconds while this shows.
    func pollsTasks(_ fleet: Fleet, _ model: FleetTasks = .shared) -> some View {
        task(id: fleet.taskHubs.map(\.hostId)) {
            while !Task.isCancelled {
                await fleet.refreshTasks(model)
                try? await Task.sleep(for: TaskWords.poll)
            }
        }
    }
}

/// Start on a tracker item: a button for one whose tracker project feeds a herder project; for
/// one that feeds none, a menu of the herder projects to run it in.
// screen: task-start
struct StartTaskButton: View {
    let task: HubTask
    let projects: [(id: ProjectId, name: String)]
    let going: Bool
    let start: (ProjectId?) -> Void

    var body: some View {
        if task.task.projectId != nil {
            Button("Start") { start(nil) }
                .buttonStyle(.secondary)
                .controlSize(.small)
                .disabled(going)
                .accessibilityIdentifier("task-start-\(task.task.task.taskId)")
        } else {
            Menu("Start") {
                Section("Run it in") {
                    ForEach(projects, id: \.id) { project in
                        Button(project.name) { start(project.id) }
                    }
                }
                if projects.isEmpty { Text("No herder projects yet") }
            }
            .menuStyle(.button)
            .buttonStyle(.secondary)
            .controlSize(.small)
            .fixedSize()
            .disabled(going)
            .help("Pick the herder project to run it in")
            .accessibilityIdentifier("task-start-\(task.task.task.taskId)")
        }
    }
}

/// A project's count of its open agent tasks, in its header: it opens Tasks on the project.
/// Nothing while it has none.
// screen: project-task-count
struct ProjectTaskCount: View {
    let fleet: Fleet
    let projectId: ProjectId
    /// In a pane's header, as its button; else an iPhone's toolbar. The toolbar, and a narrow
    /// header, have room for the number alone.
    var inHeader = false
    @Environment(\.pages) private var pages
    @Environment(\.compactActions) private var compact

    var body: some View {
        let count = TaskWords.openAgentTasks(fleet.trackerTasks, projectId: projectId)
        if count > 0 {
            Group {
                if inHeader && compact {
                    HeaderButton(symbol: TaskWords.symbol, title: "\(count)", action: open)
                        .accessibilityLabel(TaskWords.count(count))
                } else if inHeader {
                    PaneButton(title: TaskWords.count(count), symbol: TaskWords.symbol, action: open)
                } else {
                    Button(action: open) {
                        HStack(spacing: Space.p4) {
                            Image(systemName: TaskWords.symbol)
                            Text("\(count)").font(Theme.title).monospacedDigit()
                        }
                    }
                    .accessibilityLabel(TaskWords.count(count))
                }
            }
            .help("Show the project’s tasks")
            .accessibilityIdentifier("project-task-count")
        }
    }

    private func open() { pages.open(.tasks(projectId: projectId)) }
}
