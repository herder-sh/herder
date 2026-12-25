import Foundation
import Herder
@testable import HerderKit
import Testing

/// Made-up tasks, the same as the Linux app's `tasks::fixtures`.
enum TaskFixtures {
    static func task(_ tracker: Tracker, _ id: String, _ title: String, _ section: TaskSection,
                     project: ProjectId?, _ state: Herder.TaskState) -> TrackerTask {
        let (trackerProject, name, url) = switch tracker {
        case .basecamp: ("2085958499", "Website", "https://3.basecamp.com/1/buckets/2085958499/todos/\(id)")
        case .jira: ("WEB", "WEB", "https://acme.atlassian.net/browse/\(id)")
        }
        let ran = state != .new
        return TrackerTask(task: TaskRef(tracker: tracker, taskId: id, url: url), title: title,
                           trackerProject: trackerProject, trackerProjectName: name, section: section,
                           projectId: project, state: state, hostId: ran ? "devbox" : nil,
                           sessionId: ran && state != .queued ? "s-r5" : nil,
                           prUrl: state == .prOpen ? "https://github.com/herder-sh/herder/pull/1400" : nil,
                           message: state == .failed ? "the run ended without a pull request" : nil)
    }

    /// One in every state, assigned to the person and the agent's, linked to `project` or not.
    static func tasks(_ project: ProjectId) -> [TrackerTask] {
        [
            task(.jira, "WEB-12", "Fix the login redirect", .assignedToMe, project: project, .new),
            task(.jira, "WEB-31", "Cache the avatars", .assignedToMe, project: nil, .prOpen),
            task(.basecamp, "7001", "Add a dark mode toggle", .forTheAgent, project: project, .running),
            task(.basecamp, "7002", "Translate the settings page", .forTheAgent, project: project, .queued),
            task(.basecamp, "7003", "Update the pricing table", .forTheAgent, project: project, .prOpen),
            task(.basecamp, "7004", "Retire the old API keys", .forTheAgent, project: project, .failed),
            task(.basecamp, "7005", "Move the blog to the new host", .forTheAgent, project: project, .closedInTracker),
            task(.jira, "WEB-40", "Index the search page", .forTheAgent, project: project, .new),
        ]
    }

    static func on(_ tasks: [TrackerTask], hub: HostId = "h-hub") -> [HubTask] {
        tasks.map { HubTask(hub: hub, task: $0) }
    }

    /// A native task, made up, the same as the Linux app's `tasks::ledger_fixtures`, changed
    /// `minutes` after the first.
    static func entry(_ id: String, _ goal: String, _ status: LedgerStatus, minutes: Int) -> LedgerEntry {
        let at = ISO8601DateFormatter().string(from: Date(timeIntervalSince1970: 1_798_000_000 + Double(minutes * 60)))
        return LedgerEntry(entryId: id,
                           spec: LedgerEntrySpec(goal: goal, sessions: [], status: status, decisions: [], prs: [],
                                                 openQuestions: [], from: ["prompt-\(id)"], kind: .work),
                           createdAt: at, updatedAt: at)
    }

    static func item(_ tracker: Tracker, _ id: String) -> TaskRef {
        switch tracker {
        case .basecamp: TaskRef(tracker: tracker, taskId: id, url: "https://3.basecamp.com/1/buckets/2085958499/todos/\(id)")
        case .jira: TaskRef(tracker: tracker, taskId: id, url: "https://acme.atlassian.net/browse/\(id)")
        }
    }

    /// The person's native tasks: one in each status, a stalled one, two blocked, two
    /// referencing tracker items `tasks` lists, and a done one whose write-back failed.
    static func entries() -> [LedgerEntry] {
        let session = { (id: String) in LedgerSession(sessionId: id, hostId: "devbox") }
        var checkout = entry("t-1", "Fix the flaky checkout test", .active, minutes: 50)
        checkout.spec.sessions = [session("s-r5")]
        checkout.spec.from = ["prompt-a", "prompt-b"]
        checkout.spec.refs = [LedgerRef(target: .url("https://github.com/herder-sh/demo/issues/88"), role: .related,
                                        title: "Checkout test fails on Mondays")]
        var search = entry("t-2", "Index the search page", .blocked, minutes: 40)
        search.spec.sessions = [session("s-r7")]
        search.spec.refs = [LedgerRef(target: .task(item(.jira, "WEB-40")), role: .completes, title: nil)]
        search.spec.blockedOn = .pr(url: "https://github.com/herder-sh/demo/pull/1412")
        var colour = entry("t-3", "Choose the new logo colour", .blocked, minutes: 30)
        colour.spec.blockedOn = .question(sessionId: "s-agent", questionId: "q-colour")
        var notes = entry("t-4", "Draft the release notes", .active, minutes: 20)
        notes.stalled = true
        let sidebar = entry("t-5", "Tidy the docs sidebar", .open, minutes: 10)
        var pricing = entry("t-6", "Update the pricing table", .done, minutes: 60)
        pricing.spec.sessions = [session("s-r8")]
        pricing.spec.refs = [LedgerRef(target: .task(item(.basecamp, "7003")), role: .completes, title: nil)]
        pricing.spec.evidence = [.pr(url: "https://github.com/herder-sh/demo/pull/1400")]
        pricing.writeBacks = [LedgerWriteBack(task: item(.basecamp, "7003"),
                                              state: .failed(reason: "your Basecamp account can’t reach that project"))]
        let bucket = entry("t-7", "Rename the staging bucket", .dropped, minutes: 5)
        return [checkout, search, colour, notes, sidebar, pricing, bucket]
    }
}

struct TasksTests {
    private func named(_ id: ProjectId) -> String {
        ["p-site": "Website", "p-app": "app"][id] ?? id
    }

    @Test func tasksAreGroupedByHerderProjectWithUnlinkedTrackerProjectsLast() {
        let tasks = TaskFixtures.on([
            TaskFixtures.task(.jira, "WEB-1", "unlinked", .assignedToMe, project: nil, .new),
            TaskFixtures.task(.jira, "WEB-2", "site", .assignedToMe, project: "p-site", .new),
            TaskFixtures.task(.basecamp, "3", "app", .assignedToMe, project: "p-app", .new),
            TaskFixtures.task(.basecamp, "4", "agent", .forTheAgent, project: "p-app", .running),
            TaskFixtures.task(.basecamp, "5", "app again", .assignedToMe, project: "p-app", .new),
        ])
        let shown = TaskWords.sections(tasks, projectName: named, only: nil)
        #expect(shown.map(\.section) == [.assignedToMe, .forTheAgent])
        #expect(shown[0].groups.map(\.title) == ["app", "Website", "Jira · WEB"])
        #expect(shown[0].groups.map(\.linked) == [true, true, false])
        #expect(shown[0].groups[0].tasks.map(\.task.title) == ["app", "app again"])
        #expect(shown[1].groups.map { $0.tasks.map(\.task.title) } == [["agent"]])
    }

    @Test func aProjectFiltersTasksToItsOwnAndCountsItsOpenAgentTasks() {
        let tasks = TaskFixtures.on(TaskFixtures.tasks("p-app"))
        let shown = TaskWords.sections(tasks, projectName: named, only: "p-app")
        let all = shown.flatMap(\.groups).flatMap(\.tasks)
        #expect(all.count == 7)
        #expect(all.allSatisfy { $0.task.projectId == "p-app" })
        // Running, queued and new; not the PR open, failed, closed or assigned ones.
        #expect(TaskWords.openAgentTasks(tasks, projectId: "p-app") == 3)
        #expect(TaskWords.openAgentTasks(tasks, projectId: "p-site") == 0)
        #expect(TaskWords.count(1) == "1 agent task")
        #expect(TaskWords.count(3) == "3 agent tasks")
    }

    @Test func eachStateHasItsWordAndStartWaitsForARunToEnd() {
        let states: [Herder.TaskState] = [.new, .queued, .running, .prOpen, .failed, .closedInTracker]
        #expect(states.map { TaskWords.state($0).text } == ["New", "Queued", "Running", "PR open", "Failed", "Closed in tracker"])
        #expect(states.filter(TaskWords.startable) == [.new, .prOpen, .failed, .closedInTracker])
        let failed = HubTask(hub: "h-hub", task: TaskFixtures.task(.basecamp, "9", "t", .forTheAgent, project: "p-app", .failed))
        #expect(TaskWords.status(failed, hub: "home-hub") == "Basecamp · Failed · Website · on home-hub · the run ended without a pull request")
        let unlinked = HubTask(hub: "h-hub", task: TaskFixtures.task(.jira, "WEB-1", "t", .assignedToMe, project: nil, .new))
        #expect(TaskWords.status(unlinked, hub: nil) == "Jira · New")
    }

    @Test func aRefusedStartSaysWhyInASentence() {
        #expect(TaskWords.startError(title: "Fix it", why: "Jira task WEB-1 is already running")
            == "Couldn’t start “Fix it”. Jira task WEB-1 is already running.")
        #expect(TaskWords.startError(title: "Fix it", why: "connect your own Jira account to start its tasks")
            == "Couldn’t start “Fix it”. Connect your own Jira account to start its tasks.")
        #expect(TaskWords.startError(title: "Fix it", why: HerderError.newerHerder)
            == "Couldn’t start “Fix it”. \(HerderError.newerHerder)")
    }

    private func listed() -> ([HubTask], [HubEntry]) {
        (TaskFixtures.on(TaskFixtures.tasks("p-app")),
         TaskFixtures.entries().map { HubEntry(hub: "h-hub", entry: $0) })
    }

    @Test func aTrackerItemANativeTaskReferencesShowsOnlyOnThatTask() {
        let (tasks, entries) = listed()
        // WEB-40 and 7003 are on native tasks; every other item is a row of its own.
        #expect(TaskWords.unreferenced(tasks, entries: entries).map(\.task.task.taskId)
            == ["WEB-12", "WEB-31", "7001", "7002", "7004", "7005"])
        #expect(TaskWords.unreferenced(tasks, entries: []).count == 8)
    }

    @Test func nativeTasksAreUnderWayInOrderThenDoneLastChangedFirst() {
        let (tasks, entries) = listed()
        let all = TaskWords.native(entries, tasks: tasks, only: nil)
        #expect(all.underWay.map(\.entry.spec.goal) == ["Fix the flaky checkout test", "Index the search page",
                                                        "Choose the new logo colour", "Draft the release notes",
                                                        "Tidy the docs sidebar"])
        #expect(all.done.map(\.entry.spec.goal) == ["Update the pricing table", "Rename the staging bucket"])
        // A project's: those referencing one of its tracker items.
        let app = TaskWords.native(entries, tasks: tasks, only: "p-app")
        #expect(app.underWay.map(\.entry.spec.goal) == ["Index the search page"])
        #expect(app.done.map(\.entry.spec.goal) == ["Update the pricing table"])
        #expect(TaskWords.native(entries, tasks: tasks, only: "p-site").underWay.isEmpty)
    }

    @Test func aNativeTasksRowSaysStatusStalledWhatItWaitsOnAndAFailedWriteBack() {
        let (_, entries) = listed()
        #expect(entries.map { TaskWords.nativeStatus($0, hub: nil) } == [
            "", "Waits on a pull request", "Waits on your answer", "Stalled", "", "Tracker not updated", "",
        ])
        #expect(TaskWords.nativeStatus(entries[0], hub: "home-hub") == "on home-hub")
        #expect([LedgerStatus.open, .active, .blocked, .done, .dropped].map { TaskWords.native($0).text }
            == ["Open", "Active", "Blocked", "Done", "Dropped"])
        #expect(TaskWords.nativeTone(entries[3].entry) == .danger)
        #expect(TaskWords.nativeTone(entries[1].entry) == .warning)
        #expect(TaskWords.waitsOn(.text(text: "the DNS change ")) == "Waits on the DNS change")
        #expect(TaskWords.writeBackFailure(entries[5].entry.writeBacks[0])
            == "Couldn’t update Basecamp 7003. Your Basecamp account can’t reach that project.")
    }

    @Test func aReferenceSaysItsRoleAndTakesAListedItemsTitleAndState() throws {
        let (tasks, entries) = listed()
        let search = TaskWords.reference(entries[1].entry.spec.refs[0], tasks: tasks)
        #expect(search.title == "Index the search page")
        #expect(search.subtitle == "Completes · Jira · New")
        #expect(search.url == "https://acme.atlassian.net/browse/WEB-40")
        let issue = TaskWords.reference(entries[0].entry.spec.refs[0], tasks: tasks)
        #expect(issue.title == "Checkout test fails on Mondays")
        #expect(issue.subtitle == "Related · Link")
        // An item not listed is named by its tracker and id.
        let unlisted = TaskWords.reference(LedgerRef(target: .task(TaskFixtures.item(.jira, "OPS-3")), role: .related, title: nil),
                                           tasks: tasks)
        #expect(unlisted.title == "Jira OPS-3")
        #expect(unlisted.subtitle == "Related · Jira")
        #expect(TaskWords.from(0) == nil)
        #expect(TaskWords.from(1) == "From your message in the agent’s chat")
        #expect(TaskWords.from(2) == "From 2 of your messages in the agent’s chat")
        let pr = try #require(TaskWords.evidence(.pr(url: "https://github.com/herder-sh/demo/pull/1400")))
        #expect(pr.kind == "Pull request")
        #expect(pr.url == "https://github.com/herder-sh/demo/pull/1400")
        let answer = try #require(TaskWords.evidence(.answer(text: "answered in the chat")))
        #expect(answer.kind == "Answer")
        #expect(answer.url == nil)
        #expect(TaskWords.evidence(.unknown) == nil)
    }

    /// Hubs that answer the task commands and record what they were sent: `h-hub` lists the
    /// fixtures, `old-hub` is too old for tasks, `down-hub` fails.
    @MainActor final class Hubs {
        var sent: [(HostId, CommandBody)] = []
        var listed = TaskFixtures.tasks("p-app")

        func send(_ hub: HostId, _ command: CommandBody) throws -> CommandResult {
            sent.append((hub, command))
            switch command {
            case .listTasks:
                if hub == "old-hub" {
                    throw HerderError.Rejected(info: ErrorInfo(code: .badRequest, message: "unknown variant `list_tasks`, expected one of `send`"))
                }
                if hub == "down-hub" {
                    throw HerderError.Rejected(info: ErrorInfo(code: .internal, message: "the hub is restarting"))
                }
                return .tasks(tasks: listed)
            case .listLedger:
                if hub == "old-hub" {
                    throw HerderError.Rejected(info: ErrorInfo(code: .badRequest, message: "unknown variant `list_ledger`, expected one of `send`"))
                }
                if hub == "down-hub" {
                    throw HerderError.Rejected(info: ErrorInfo(code: .internal, message: "the hub is restarting"))
                }
                return .ledger(entries: TaskFixtures.entries())
            case .startTask(_, let taskId, let projectId):
                if taskId == "7004" {
                    throw HerderError.Rejected(info: ErrorInfo(code: .conflict, message: "Basecamp task 7004 is already running"))
                }
                guard let index = listed.firstIndex(where: { $0.task.taskId == taskId }) else {
                    throw HerderError.Rejected(info: ErrorInfo(code: .notFound, message: "no task \(taskId)"))
                }
                listed[index].state = .queued
                listed[index].projectId = listed[index].projectId ?? projectId
                return .task(task: listed[index])
            default:
                return .applied
            }
        }
    }

    @MainActor @Test func theHubsAreAskedAndAStartGoesToTheTasksHub() async throws {
        let hubs = Hubs()
        let send: FleetTasks.Send = { try hubs.send($0, $1) }
        let model = FleetTasks()
        await model.refresh(hubs: ["h-hub", "old-hub", "down-hub"], send: send)
        #expect(model.tasks(hubs: ["h-hub", "old-hub", "down-hub"]).count == 8)
        #expect(model.entries(hubs: ["h-hub", "old-hub", "down-hub"]).count == 7)
        if case .loaded(let none)? = model.ledger["old-hub"] {
            #expect(none.isEmpty)
        } else {
            Issue.record("the old hub's native tasks")
        }
        if case .failed(let why)? = model.ledger["down-hub"] {
            #expect(why == "the hub is restarting")
        } else {
            Issue.record("the down hub's failure to list its native tasks")
        }
        // A hub too old for tasks has none; one that fails says why.
        if case .loaded(let none)? = model.read["old-hub"] {
            #expect(none.isEmpty)
        } else {
            Issue.record("the old hub's tasks")
        }
        if case .failed(let why)? = model.read["down-hub"] {
            #expect(why == "the hub is restarting")
        } else {
            Issue.record("the down hub's failure")
        }

        // An unlinked task starts in the project picked, on its hub.
        let unlinked = try #require(model.tasks(hubs: ["h-hub"]).first { $0.task.task.taskId == "WEB-31" })
        try await model.start(unlinked, projectId: "p-app", send: send)
        let last = try #require(hubs.sent.last)
        #expect(last.0 == "h-hub")
        if case .startTask(let tracker, let taskId, let projectId) = last.1 {
            #expect(tracker == .jira)
            #expect(taskId == "WEB-31")
            #expect(projectId == "p-app")
        } else {
            Issue.record("Start sent \(last.1)")
        }
        let started = try #require(model.tasks(hubs: ["h-hub"]).first { $0.task.task.taskId == "WEB-31" })
        #expect(started.task.state == .queued)
        #expect(model.starting.isEmpty)
        // Tasks never changes a native task: it only lists them.
        #expect(!hubs.sent.contains { if case .putLedgerEntry = $0.1 { true } else if case .deleteLedgerEntry = $0.1 { true } else { false } })

        // A refusal is thrown, for Tasks to say in plain words.
        let failed = try #require(model.tasks(hubs: ["h-hub"]).first { $0.task.task.taskId == "7004" })
        await #expect(throws: HerderError.self) { try await model.start(failed, projectId: nil, send: send) }
        #expect(model.starting.isEmpty)
    }
}
