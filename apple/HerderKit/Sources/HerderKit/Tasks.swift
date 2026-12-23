import Herder
import SwiftUI

// Tasks (docs/specs/agent-todos.md, "One list of tasks"), as the Linux app's `tasks.rs`: one
// list of the person's native tasks, which their agent keeps in its ledger, and the Basecamp
// to-dos and Jira issues of every hub this device is on that no native task references. It is
// in sections: Under way, the native tasks not finished; Assigned to me and For the agent, the
// tracker items, each grouped by herder project with the tracker projects no herder project
// takes tasks from last; and Done, the finished native tasks.
//
// A native task is read-only here: the agent owns it. Its row shows its goal, status, whether
// it stalled and what it waits on; opened, its sessions, references, evidence, the message it
// came from and a write-back that failed. A tracker item shows its tracker, title and state,
// links to its session and pull request, opens its page, and has Start while it is not
// running; one of an unlinked tracker project asks which herder project to run it in. An item
// a native task references shows only as that task's reference.
//
// Nothing pushes tasks to the apps: the hubs are asked with `list_ledger` and `list_tasks` when
// Tasks or a project's list shows, on pull to refresh, every 30 seconds while either shows,
// and after a Start.

/// A task as a hub listed it.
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

/// A section's tasks of one herder project, or of one tracker project no herder project takes
/// tasks from.
struct TaskGroup: Identifiable {
    let id: String
    /// The herder project's name, or "Basecamp · Website".
    let title: String
    /// Whether a herder project takes its tasks: Start runs them there.
    let linked: Bool
    var tasks: [HubTask]
}

/// A section of Tasks, its groups in order.
struct TaskSectionGroups: Identifiable {
    let section: TaskSection
    let groups: [TaskGroup]
    var id: String { TaskWords.title(section) }
}

/// How Tasks says things, the same words as the Linux app's `tasks.rs`.
enum TaskWords {
    /// How often the hubs are asked again while Tasks or a project's list shows.
    static let poll = Duration.seconds(30)
    /// Tasks' symbol, in the sidebar and the buttons that open it.
    static let symbol = "checklist"

    static func title(_ section: TaskSection) -> String {
        switch section {
        case .assignedToMe: "Assigned to me"
        case .forTheAgent: "For the agent"
        }
    }

    /// What a section with no tasks says.
    static func empty(_ section: TaskSection) -> String {
        switch section {
        case .assignedToMe: "Nothing is assigned to you"
        case .forTheAgent: "No tasks for the agent"
        }
    }

    /// A state's word, and its dot's tone.
    static func state(_ state: Herder.TaskState) -> (text: String, tone: Tone) {
        switch state {
        case .new: ("New", .neutral)
        case .queued: ("Queued", .info)
        case .running: ("Running", .success)
        case .prOpen: ("PR open", .success)
        case .failed: ("Failed", .danger)
        case .closedInTracker: ("Closed in tracker", .neutral)
        }
    }

    /// Whether a task has Start: not while its run waits or goes, which the hub refuses.
    static func startable(_ state: Herder.TaskState) -> Bool {
        state != .queued && state != .running
    }

    /// What a task's row says under its title: its tracker, its state, the tracker project
    /// when the group does not say it, the hub when there are several, and why it failed.
    static func status(_ task: HubTask, hub: String?) -> String {
        var parts = [task.task.task.tracker.name, Self.state(task.task.state).text]
        if task.task.projectId != nil { parts.append(task.task.trackerProjectName) }
        if let hub { parts.append("on \(hub)") }
        if task.task.state == .failed, let message = task.task.message { parts.append(message) }
        return parts.joined(separator: " · ")
    }

    /// The sections, Assigned to me first, of `tasks` (of the herder project `only`, when
    /// given): each by herder project in name order, then the tracker projects no herder
    /// project takes tasks from, by name. A task keeps the order its hub listed it in.
    static func sections(_ tasks: [HubTask], projectName: (ProjectId) -> String,
                         only: ProjectId?) -> [TaskSectionGroups] {
        [TaskSection.assignedToMe, .forTheAgent].map { section in
            var groups: [TaskGroup] = []
            for task in tasks where task.task.section == section && (only == nil || task.task.projectId == only) {
                let tracker = task.task.task.tracker
                let (id, title) = if let project = task.task.projectId {
                    ("project/\(project)", projectName(project))
                } else {
                    ("tracker/\(tracker.slug)/\(task.task.trackerProject)", "\(tracker.name) · \(task.task.trackerProjectName)")
                }
                if let index = groups.firstIndex(where: { $0.id == id }) {
                    groups[index].tasks.append(task)
                } else {
                    groups.append(TaskGroup(id: id, title: title, linked: task.task.projectId != nil, tasks: [task]))
                }
            }
            groups.sort { a, b in
                (a.linked ? 0 : 1, a.title.lowercased(), a.id) < (b.linked ? 0 : 1, b.title.lowercased(), b.id)
            }
            return TaskSectionGroups(section: section, groups: groups)
        }
    }

    /// How many of the agent's tasks of `projectId` are open: new, queued or running.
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
    private static func sentence(_ why: String) -> String {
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

    /// What Start on a tracker item sends its hub: P42's `start_task`, a hand run of it. This
    /// is the one place that decides what Start does (the spec's open question).
    static func startCommand(_ task: HubTask, projectId: ProjectId?) -> CommandBody {
        .startTask(tracker: task.task.task.tracker, taskId: task.task.task.taskId, projectId: projectId)
    }

    // MARK: Native tasks

    /// A native task's status word, and its dot's tone.
    static func native(_ status: LedgerStatus) -> (text: String, tone: Tone) {
        switch status {
        case .open: ("Open", .neutral)
        case .active: ("Active", .success)
        case .blocked: ("Blocked", .warning)
        case .done: ("Done", .info)
        case .dropped: ("Dropped", .neutral)
        }
    }

    /// A native task's dot: a stalled one's is red, else its status's.
    static func nativeTone(_ entry: LedgerEntry) -> Tone {
        entry.stalled ? .danger : native(entry.spec.status).tone
    }

    /// Whether a native task is finished: done or dropped.
    static func finished(_ status: LedgerStatus) -> Bool {
        status == .done || status == .dropped
    }

    /// What a native task waits on, in plain words.
    static func waitsOn(_ wait: LedgerWait) -> String {
        switch wait {
        case .session: "Waits on a session"
        case .question: "Waits on your answer"
        case .pr: "Waits on a pull request"
        case .text(let text): "Waits on \(text.trimmingCharacters(in: .whitespacesAndNewlines))"
        case .unknown: "Waits on something"
        }
    }

    /// Why a write-back to a tracker did not happen, for the person; nil for one that did.
    static func writeBackFailure(_ writeBack: LedgerWriteBack) -> String? {
        guard case .failed(let reason) = writeBack.state else { return nil }
        return "Couldn’t update \(writeBack.task.tracker.name) \(writeBack.task.taskId). \(sentence(reason))"
    }

    /// What a native task's row says under its goal, beside its status: whether it stalled,
    /// what it waits on, that a tracker was not updated, and its hub when there are several.
    static func nativeStatus(_ entry: HubEntry, hub: String?) -> String {
        let task = entry.entry
        var parts: [String] = []
        if task.stalled { parts.append("Stalled") }
        if let wait = task.spec.blockedOn { parts.append(waitsOn(wait)) }
        if task.writeBacks.contains(where: { writeBackFailure($0) != nil }) { parts.append("Tracker not updated") }
        if let hub { parts.append("on \(hub)") }
        return parts.joined(separator: " · ")
    }

    /// Whether `entry` references the tracker item `item`, in either role.
    static func references(_ entry: LedgerEntry, _ item: TaskRef) -> Bool {
        entry.spec.refs.contains { ref in
            if case .task(let task) = ref.target { return task.tracker == item.tracker && task.taskId == item.taskId }
            return false
        }
    }

    /// The tracker items no native task references, in their order: a referenced one shows
    /// only as its task's reference.
    static func unreferenced(_ tasks: [HubTask], entries: [HubEntry]) -> [HubTask] {
        tasks.filter { task in !entries.contains { references($0.entry, task.task.task) } }
    }

    /// The native tasks Tasks shows, under way and finished (of the herder project `only`, when
    /// given: those referencing one of its tracker items). Those under way keep the order their
    /// hub listed them in; the finished ones are last changed first.
    static func native(_ entries: [HubEntry], tasks: [HubTask],
                       only: ProjectId?) -> (underWay: [HubEntry], done: [HubEntry]) {
        let shown = entries.filter { entry in
            guard let only else { return true }
            return tasks.contains { $0.task.projectId == only && references(entry.entry, $0.task.task) }
        }
        let done = shown.filter { finished($0.entry.spec.status) }.sorted { a, b in
            (Timestamp.date(a.entry.updatedAt) ?? .distantPast) > (Timestamp.date(b.entry.updatedAt) ?? .distantPast)
        }
        return (shown.filter { !finished($0.entry.spec.status) }, done)
    }

    /// A reference's role, as its row says it.
    static func role(_ role: LedgerRefRole) -> String {
        switch role {
        case .completes: "Completes"
        case .related: "Related"
        }
    }

    /// A reference's row: its title, what it says under it, and the page it opens. A tracker
    /// item takes its title and state from its listing when it has none of its own.
    static func reference(_ ref: LedgerRef, tasks: [HubTask]) -> (title: String, subtitle: String, url: String) {
        switch ref.target {
        case .task(let item):
            let listed = tasks.first { $0.task.task.tracker == item.tracker && $0.task.task.taskId == item.taskId }
            var parts = [role(ref.role), item.tracker.name]
            if let listed { parts.append(state(listed.task.state).text) }
            return (ref.title ?? listed?.task.title ?? "\(item.tracker.name) \(item.taskId)",
                    parts.joined(separator: " · "), item.url)
        case .url(let url):
            return (ref.title ?? url, "\(role(ref.role)) · Link", url)
        }
    }

    /// Where a native task came from: the person's messages in their agent's chat, which it
    /// does not link to one by one. Nil when it names none.
    static func from(_ count: Int) -> String? {
        switch count {
        case 0: nil
        case 1: "From your message in the agent’s chat"
        default: "From \(count) of your messages in the agent’s chat"
        }
    }

    /// A piece of evidence's row: what it says, what kind it is, and the page it opens, if
    /// any. Nil for a kind newer than this build.
    static func evidence(_ evidence: LedgerEvidence) -> (text: String, kind: String, url: String?)? {
        switch evidence {
        case .pr(let url): return (text: url, kind: "Pull request", url: url)
        case .deploy(let url): return (text: url, kind: "Deploy", url: url)
        case .answer(let text): return (text: text, kind: "Answer", url: nil)
        case .other(let text): return (text: text, kind: "Evidence", url: nil)
        case .unknown: return nil
        }
    }
}

/// The tasks every hub last listed, shared by Tasks and the projects' counts.
@MainActor @Observable
final class FleetTasks {
    typealias Send = @MainActor (HostId, CommandBody) async throws -> CommandResult

    static let shared = FleetTasks()

    /// What each hub last answered to `list_tasks`.
    private(set) var read: [HostId: Load<[TrackerTask]>] = [:]
    /// What each hub last answered to `list_ledger`: the person's native tasks.
    private(set) var ledger: [HostId: Load<[LedgerEntry]>] = [:]
    /// The tasks being started, by `HubTask.id`.
    private(set) var starting: Set<String> = []

    /// Every task `hubs` last listed, in their order.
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

    /// Asks each of `hubs` for its native tasks and its tasks. A hub too old for them has none;
    /// a failure to ask again keeps what it listed before.
    func refresh(hubs: [HostId], send: Send) async {
        for hub in hubs {
            do {
                guard case .ledger(let entries) = try await send(hub, .listLedger) else {
                    throw HerderError.Local(detail: "the hub did not list its tasks")
                }
                ledger[hub] = .loaded(entries)
            } catch let error as HerderError where error.needsNewerHerder {
                ledger[hub] = .loaded([])
            } catch {
                if case .loaded? = ledger[hub] {} else { ledger[hub] = .failed(describe(error)) }
            }
            do {
                guard case .tasks(let tasks) = try await send(hub, .listTasks) else {
                    throw HerderError.Local(detail: "the hub did not list its tasks")
                }
                read[hub] = .loaded(tasks)
            } catch let error as HerderError where error.needsNewerHerder {
                read[hub] = .loaded([])
            } catch {
                if case .loaded? = read[hub] { continue }
                read[hub] = .failed(describe(error))
            }
        }
    }

    /// Starts `task`, in `projectId` when its tracker project feeds none, and shows how it
    /// stands after; a refusal is thrown.
    func start(_ task: HubTask, projectId: ProjectId?, send: Send) async throws {
        starting.insert(task.id)
        defer { starting.remove(task.id) }
        let ref = task.task.task
        let answer = try await send(task.hub, TaskWords.startCommand(task, projectId: projectId))
        if case .task(let started) = answer, case .loaded(var tasks)? = read[task.hub],
           let index = tasks.firstIndex(where: { $0.task.tracker == ref.tracker && $0.task.taskId == ref.taskId }) {
            tasks[index] = started
            read[task.hub] = .loaded(tasks)
        }
    }
}

extension Fleet {
    /// The hubs Tasks asks: those this device is on, connected.
    var taskHubs: [Machine] {
        machines.filter { $0.isHub && $0.role != nil && $0.connection == .connected }
    }

    /// Every task the hubs last listed.
    var trackerTasks: [HubTask] {
        FleetTasks.shared.tasks(hubs: taskHubs.map(\.hostId))
    }

    /// Every native task the hubs last listed.
    var nativeTasks: [HubEntry] {
        FleetTasks.shared.entries(hubs: taskHubs.map(\.hostId))
    }

    /// A session's name, as the machines list it: its title, its task, or "Session".
    func sessionName(_ sessionId: SessionId) -> String {
        let head = machines.lazy.flatMap(\.sessions).first { $0.sessionId == sessionId }
        return head?.title ?? head?.task ?? "Session"
    }

    /// Asks the hubs for their tasks.
    func refreshTasks() async {
        let client = client
        await FleetTasks.shared.refresh(hubs: taskHubs.map(\.hostId)) { hub, command in
            try await client.send(hostId: hub, command: command)
        }
    }

    /// Starts `task` on its hub; a refusal is thrown.
    func startTask(_ task: HubTask, projectId: ProjectId?) async throws {
        let client = client
        try await FleetTasks.shared.start(task, projectId: projectId) { hub, command in
            try await client.send(hostId: hub, command: command)
        }
    }
}

extension View {
    /// Asks the hubs for their tasks now and every 30 seconds while this shows.
    func pollsTasks(_ fleet: Fleet) -> some View {
        task(id: fleet.taskHubs.map(\.hostId)) {
            while !Task.isCancelled {
                await fleet.refreshTasks()
                try? await Task.sleep(for: TaskWords.poll)
            }
        }
    }
}

/// Tasks: the sidebar's on the Mac and iPad, a page of the Projects tab on iPhone, and a
/// project's, filtered to it, from its count.
// screen: tasks
struct TasksView: View {
    let fleet: Fleet
    /// The herder project the list is filtered to; nil for every task.
    @State private var only: ProjectId?
    @State private var refusal: String?
    @Environment(\.openURL) private var openURL

    init(fleet: Fleet, only: ProjectId? = nil) {
        self.fleet = fleet
        _only = State(initialValue: only)
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 26) {
                content
            }
            .pageColumn(width: Theme.settingsWidth)
            .padding(.vertical, Space.p20)
        }
        .background(.ground)
        .refreshable { await fleet.refreshTasks() }
        .pollsTasks(fleet)
        .navigationTitle("Tasks")
        .accessibilityIdentifier("tasks")
    }

    @ViewBuilder private var content: some View {
        let model = FleetTasks.shared
        let hubs = fleet.taskHubs
        let several = hubs.count > 1
        let tasks = fleet.trackerTasks
        let entries = fleet.nativeTasks
        let native = TaskWords.native(entries, tasks: tasks, only: only)
        let shown = TaskWords.sections(TaskWords.unreferenced(tasks, entries: entries),
                                       projectName: fleet.projectName, only: only)
        let projects = JobSheet.projects(fleet)
        if hubs.isEmpty {
            EmptyState(symbol: TaskWords.symbol, title: "Tasks need a hub",
                       message: "Your agent’s tasks, Basecamp to-dos and Jira issues come through a hub.")
                .frame(maxWidth: .infinity, minHeight: 240)
        } else {
            if let only {
                Callout(tone: .info, title: "Only \(fleet.projectName(only))’s tasks") {
                    Button("Show all") { self.only = nil }.buttonStyle(.secondary)
                }
            }
            if let refusal {
                Callout(tone: .danger, title: refusal) {
                    Button("Dismiss") { self.refusal = nil }.buttonStyle(.secondary)
                }
            }
            ForEach(hubs, id: \.hostId) { hub in
                let whys = Self.failures(model, hub: hub.hostId)
                if !whys.isEmpty {
                    Callout(tone: .danger, title: "Couldn’t list the tasks on \(hub.name)", message: whys) {
                        Button("Try again") { Task { await fleet.refreshTasks() } }.buttonStyle(.secondary)
                    }
                }
            }
            if hubs.allSatisfy({ model.read[$0.hostId] == nil && model.ledger[$0.hostId] == nil }) {
                ProgressView().controlSize(.small).frame(maxWidth: .infinity, minHeight: 120)
            } else {
                nativeSection("Under way", native.underWay, empty: "No tasks under way", tasks: tasks, hubs: hubs)
                ForEach(shown) { section in
                    VStack(alignment: .leading, spacing: Space.p12) {
                        Text(TaskWords.title(section.section)).font(Theme.heading).foregroundStyle(Theme.text)
                        if section.groups.isEmpty {
                            SettingsGroup { EmptyRow(text: TaskWords.empty(section.section)) }
                        }
                        ForEach(section.groups) { group in
                            SettingsList(title: group.title, caption: group.linked ? "" : "Feeds no herder project") {
                                ForEach(Array(group.tasks.enumerated()), id: \.element.id) { index, task in
                                    if index > 0 { RowDivider() }
                                    row(task, hub: several ? hubs.first { $0.hostId == task.hub }?.name : nil,
                                        going: model.starting.contains(task.id), projects: projects)
                                }
                            }
                        }
                    }
                }
                if !native.done.isEmpty {
                    nativeSection("Done", native.done, empty: nil, tasks: tasks, hubs: hubs)
                }
            }
        }
    }

    /// Why a hub's lists failed, as one message; empty when neither did.
    private static func failures(_ model: FleetTasks, hub: HostId) -> String {
        var whys: [String] = []
        if case .failed(let why)? = model.ledger[hub] { whys.append(why) }
        if case .failed(let why)? = model.read[hub], !whys.contains(why) { whys.append(why) }
        return whys.joined(separator: " ")
    }

    /// A section of native tasks, under its heading.
    private func nativeSection(_ title: String, _ entries: [HubEntry], empty: String?,
                               tasks: [HubTask], hubs: [Machine]) -> some View {
        VStack(alignment: .leading, spacing: Space.p12) {
            Text(title).font(Theme.heading).foregroundStyle(Theme.text)
            SettingsGroup {
                if entries.isEmpty, let empty { EmptyRow(text: empty) }
                ForEach(Array(entries.enumerated()), id: \.element.id) { index, entry in
                    if index > 0 { RowDivider() }
                    NativeTaskRow(entry: entry, hub: hubs.count > 1 ? hubs.first { $0.hostId == entry.hub }?.name : nil,
                                  tasks: tasks, fleet: fleet) { host, session in open(host: host, session: session) }
                }
            }
        }
    }

    /// A task's row: its tracker's logo, title and state, its session's and pull request's
    /// links and Start; the row opens the task's page.
    private func row(_ task: HubTask, hub: String?, going: Bool,
                     projects: [(id: ProjectId, name: String)]) -> some View {
        let ref = task.task.task
        return DataRow(title: task.task.title, subtitle: TaskWords.status(task, hub: hub),
                       open: { if let url = URL(string: ref.url) { openURL(url) } }) {
            IntegrationLogo(integration: ref.tracker.integration, size: 28)
        } accessories: {
            if let host = task.task.hostId, let session = task.task.sessionId {
                Button("Session") { open(host: host, session: session) }
                    .buttonStyle(.secondary)
                    .help("Open its session in herder")
            }
            if let pr = task.task.prUrl, let url = URL(string: pr) {
                Button("Pull request") { openURL(url) }
                    .buttonStyle(.secondary)
                    .help(pr)
            }
            if TaskWords.startable(task.task.state) {
                StartTaskButton(task: task, projects: projects, going: going) { projectId in
                    start(task, projectId: projectId)
                }
            }
        }
        .subtitleDot(TaskWords.state(task.task.state).tone)
        .help("Open in \(ref.tracker.name)")
        .accessibilityIdentifier("task-\(ref.taskId)")
    }

    private func start(_ task: HubTask, projectId: ProjectId?) {
        Task {
            do {
                try await fleet.startTask(task, projectId: projectId)
                refusal = nil
            } catch {
                refusal = TaskWords.startError(title: task.task.title, why: describe(error))
            }
            await fleet.refreshTasks()
        }
    }

    /// Opens a run's session: on its machine, or the hub's copy of it when this device does
    /// not reach that machine.
    private func open(host: HostId, session: SessionId) {
        let lists = fleet.machines.filter { $0.sessions.contains { $0.sessionId == session } }
        let machine = lists.first { $0.hostId == host } ?? lists.first
        let key = SessionKey(hostId: machine?.hostId ?? host, sessionId: session)
        if let url = URL(string: ShortcutActions.link(key)) { openURL(url) }
    }
}

/// A native task: its goal, status, whether it stalled and what it waits on; opened, its
/// sessions, references, evidence, the message it came from, and each write-back that failed.
/// Nothing on it changes the task: the agent owns it.
// screen: native-task
struct NativeTaskRow: View {
    let entry: HubEntry
    let hub: String?
    let tasks: [HubTask]
    let fleet: Fleet
    let openSession: (HostId, SessionId) -> Void
    @State private var expanded = false
    @Environment(\.openURL) private var openURL

    var body: some View {
        let spec = entry.entry.spec
        VStack(alignment: .leading, spacing: 0) {
            DataRow(title: spec.goal, subtitle: TaskWords.nativeStatus(entry, hub: hub),
                    open: { withAnimation(Motion.quick) { expanded.toggle() } }) {
                Image(systemName: TaskWords.symbol)
                    .foregroundStyle(Theme.tertiary)
                    .frame(width: 28)
            } accessories: {
                HStack(spacing: Space.p6) {
                    Circle().fill(TaskWords.nativeTone(entry.entry).foreground).frame(width: 6, height: 6)
                    Text(TaskWords.native(spec.status).text).font(Theme.meta).foregroundStyle(Theme.secondary)
                }
                .accessibilityElement(children: .combine)
            }
            .accessibilityIdentifier("native-task-\(entry.entry.entryId)")
            if expanded {
                VStack(alignment: .leading, spacing: 0) { detail }
                    .padding(.leading, Space.p20)
            }
        }
    }

    @ViewBuilder private var detail: some View {
        let spec = entry.entry.spec
        ForEach(Array(entry.entry.writeBacks.compactMap(TaskWords.writeBackFailure).enumerated()), id: \.offset) { _, failure in
            DataRow(title: failure, subtitle: "Its tracker was left as it was") {
                Image(systemName: "exclamationmark.triangle").foregroundStyle(Tone.danger.foreground).frame(width: 20)
            } accessories: { EmptyView() }
        }
        ForEach(spec.sessions, id: \.sessionId) { session in
            DataRow(title: fleet.sessionName(session.sessionId), subtitle: "A session on this task") {
                Image(systemName: "terminal").foregroundStyle(Theme.tertiary).frame(width: 20)
            } accessories: {
                Button("Open") { openSession(session.hostId, session.sessionId) }
                    .buttonStyle(.secondary)
                    .help("Open the session in herder")
            }
        }
        ForEach(Array(spec.refs.enumerated()), id: \.offset) { _, ref in
            let shown = TaskWords.reference(ref, tasks: tasks)
            DataRow(title: shown.title, subtitle: shown.subtitle,
                    open: { if let url = URL(string: shown.url) { openURL(url) } }) {
                if case .task(let item) = ref.target {
                    IntegrationLogo(integration: item.tracker.integration, size: 20)
                } else {
                    Image(systemName: "link").foregroundStyle(Theme.tertiary).frame(width: 20)
                }
            } accessories: { EmptyView() }
            .help(shown.url)
        }
        ForEach(Array(spec.evidence.compactMap(TaskWords.evidence).enumerated()), id: \.offset) { _, evidence in
            DataRow(title: evidence.text, subtitle: evidence.kind, open: opener(evidence.url)) {
                Image(systemName: "checkmark.seal").foregroundStyle(Theme.tertiary).frame(width: 20)
            } accessories: { EmptyView() }
        }
        if let from = TaskWords.from(spec.from.count) {
            DataRow(title: from, subtitle: "Tell the agent there to change this task") {
                Image(systemName: "bubble.left").foregroundStyle(Theme.tertiary).frame(width: 20)
            } accessories: { EmptyView() }
        }
    }

    /// Opens a piece of evidence's page; nil for one with none.
    private func opener(_ page: String?) -> (() -> Void)? {
        guard let page, let url = URL(string: page) else { return nil }
        return { openURL(url) }
    }
}

/// Start: a button for a task whose tracker project feeds a herder project; for one that feeds
/// none, a menu of the herder projects to run it in.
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
            .fixedSize()
            .disabled(going)
            .help("Pick the herder project to run it in")
            .accessibilityIdentifier("task-start-\(task.task.task.taskId)")
        }
    }
}

/// A project's count of its open agent tasks, in its header: it opens Tasks filtered to the
/// project. Nothing while it has none.
// screen: project-task-count
struct ProjectTaskCount: View {
    let fleet: Fleet
    let projectId: ProjectId
    @Environment(\.pages) private var pages

    var body: some View {
        let count = TaskWords.openAgentTasks(fleet.trackerTasks, projectId: projectId)
        if count > 0 {
            PaneButton(title: TaskWords.count(count), symbol: TaskWords.symbol) {
                pages.open(.tasks(projectId: projectId))
            }
            .help("Show the project’s tasks")
            .accessibilityIdentifier("project-task-count")
        }
    }
}
