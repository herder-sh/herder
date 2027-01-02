import Foundation
import Herder
@testable import HerderKit
import Testing

/// Made-up tasks: tracker items, native tasks and a project's areas, for the board's tests and
/// screenshots.
enum TaskFixtures {
    static let web: ProjectId = "github.com/acme/web"
    static let api: ProjectId = "github.com/acme/api"

    static func task(_ tracker: Tracker, _ id: String, _ title: String, _ section: TaskSection,
                     project: ProjectId?, _ state: Herder.TaskState, area: AreaId? = nil,
                     entry: LedgerEntryId? = nil) -> TrackerTask {
        let (trackerProject, name, url) = switch tracker {
        case .basecamp: ("2085958499", "Website", "https://3.basecamp.com/1/buckets/2085958499/todos/\(id)")
        case .jira: ("WEB", "WEB", "https://acme.atlassian.net/browse/\(id)")
        }
        let ran = state != .new
        return TrackerTask(task: TaskRef(tracker: tracker, taskId: id, url: url), title: title,
                           trackerProject: trackerProject, trackerProjectName: name, section: section,
                           projectId: project, state: state, hostId: ran ? "devbox" : nil,
                           sessionId: ran && state != .queued ? "s-r5" : nil,
                           prUrl: state == .prOpen ? "https://github.com/acme/web/pull/1400" : nil,
                           message: state == .failed ? "the run ended without a pull request" : nil,
                           entryId: entry, areaId: area)
    }

    static func area(_ id: AreaId, _ name: String, default isDefault: Bool = false, archived: Bool = false,
                     links: [AreaLink] = []) -> ProjectArea {
        ProjectArea(areaId: id, name: name, default: isDefault, archived: archived, links: links)
    }

    /// acme/web's areas: Support, Design, Bugs (the default), Features, and Growth archived.
    static let areas: [ProjectArea] = [
        area("a-support", "Support", links: [.basecampList(listId: "list-support")]),
        area("a-design", "Design", links: [.basecampList(listId: "list-design"), .jiraLabel(name: "ui")]),
        area("a-bugs", "Bugs", default: true),
        area("a-features", "Features", links: [.jiraComponent(name: "Features")]),
        area("a-growth", "Growth", archived: true),
    ]

    static func criterion(_ text: String, _ state: LedgerCriterionState, _ evidence: String? = nil) -> LedgerCriterion {
        LedgerCriterion(text: text, state: state, evidence: evidence)
    }

    /// A native task. `updated` is when it last changed; today unless said.
    static func entry(_ id: String, _ goal: String, _ status: LedgerStatus, area: AreaId? = nil,
                      sessions: [LedgerSession] = [], criteria: [LedgerCriterion] = [],
                      blockedOn: LedgerWait? = nil, questions: [String] = [], evidence: [LedgerEvidence] = [],
                      refs: [LedgerRef] = [], failures: UInt32 = 0, checkedBy: SessionId? = nil,
                      stalled: Bool = false, updated: Date = .now) -> LedgerEntry {
        let spec = LedgerEntrySpec(goal: goal, sessions: sessions, status: status, decisions: [], prs: [],
                                   openQuestions: questions, refs: refs, evidence: evidence, blockedOn: blockedOn,
                                   kind: .work, criteria: criteria, area: area)
        let stamp = updated.ISO8601Format()
        return LedgerEntry(entryId: id, spec: spec, createdAt: stamp, updatedAt: stamp, stalled: stalled,
                           checkedBy: checkedBy, checkFailures: failures)
    }

    static func session(_ id: SessionId) -> LedgerSession { LedgerSession(sessionId: id, hostId: "devbox") }

    static func completes(_ tracker: Tracker, _ id: String) -> LedgerRef {
        LedgerRef(target: .task(TaskRef(tracker: tracker, taskId: id, url: "https://example.com/\(id)")), role: .completes)
    }

    /// One of each kind the board shows, in acme/web's areas.
    static func entries(yesterday: Date = Date.now.addingTimeInterval(-2 * 86_400)) -> [LedgerEntry] {
        let three = [criterion("Cards keep 16 pt padding", .passed, "Snapshot test passed"),
                     criterion("Works in dark mode", .passed),
                     criterion("No layout jump on load", .pending)]
        return [
            entry("e-question", "Pick the refund policy for annual plans", .blocked, area: "a-support",
                  blockedOn: .question(sessionId: "s-agent", questionId: "q1"),
                  questions: ["Refund in full within 30 days, or pro rata?"]),
            entry("e-failed", "Hotel card spacing on iPhone", .active, area: "a-design",
                  criteria: [criterion("Card padding is 16 pt", .failed, "padding 12 pt, spec 16 pt")], failures: 2),
            entry("e-merge", "Retry webhooks with backoff", .checking, area: "a-bugs",
                  criteria: [criterion("Retries back off", .passed), criterion("Gives up after 5", .passed)],
                  evidence: [.pr(url: "https://github.com/acme/web/pull/3410")], checkedBy: "s-checker"),
            entry("e-open", "Write the onboarding email copy", .open, area: "a-features"),
            entry("e-working", "Add a dark mode toggle", .active, area: "a-design", sessions: [session("s-dark")]),
            entry("e-blocked", "Upgrade the payments SDK", .blocked, area: "a-bugs",
                  blockedOn: .pr(url: "https://github.com/acme/web/pull/3399")),
            entry("e-checking", "Search results show prices", .checking, area: "a-features",
                  criteria: three, evidence: [.other(text: "Tests pass")]),
            entry("e-done", "Fix the login redirect", .done, area: "a-bugs",
                  criteria: [criterion("Redirect keeps the path", .passed)], checkedBy: "s-checker"),
            entry("e-old", "Rotate the staging keys", .done, area: "a-support", updated: yesterday),
            entry("e-dropped", "Try another font", .dropped, area: "a-design"),
            entry("e-native", "Summarise last week's support tickets", .active, sessions: [session("s-api")],
                  refs: [completes(.basecamp, "7001")]),
        ]
    }

    /// Tracker items: one new, one a task completes, one closed, one running a hand run.
    static func items() -> [TrackerTask] {
        [
            task(.basecamp, "7001", "Summarise support tickets", .forTheAgent, project: web, .new, area: "a-support"),
            task(.jira, "WEB-88", "Export bookings as CSV", .assignedToMe, project: web, .new, area: "a-features"),
            task(.basecamp, "7005", "Move the blog to the new host", .forTheAgent, project: web, .closedInTracker),
            task(.basecamp, "7006", "Translate the settings page", .forTheAgent, project: api, .running),
        ]
    }

    static func on(_ tasks: [TrackerTask], hub: HostId = "h-hub") -> [HubTask] {
        tasks.map { HubTask(hub: hub, task: $0) }
    }

    static func cards(entries: [LedgerEntry] = entries(), items: [TrackerTask] = items(), showsUnlinked: Bool = false,
                      sessionProject: @escaping (SessionId) -> ProjectId? = { $0 == "s-api" ? api : nil }) -> [BoardCard] {
        TaskBoard.cards(entries: entries.map { HubEntry(hub: "h-hub", entry: $0) }, items: on(items),
                        areas: [AreaKey(hub: "h-hub", projectId: web): areas], showsUnlinked: showsUnlinked,
                        sessionProject: sessionProject)
    }
}

struct TasksTests {
    private func name(_ id: ProjectId) -> String { id == TaskFixtures.web ? "web" : id == TaskFixtures.api ? "api" : id }

    private func titles(_ cards: [BoardCard]?) -> [String] { (cards ?? []).map(\.title) }

    @Test func offlineHubsAreAQuietNoteThatExplainsItself() {
        #expect(TaskWords.offline([]) == nil)
        let one = TaskWords.offline([("draugelis", false)])
        #expect(one?.text == "draugelis offline")
        #expect(one?.detail == "draugelis is offline. Its tasks show once herder reaches it again.")
        let two = TaskWords.offline([("draugelis", false), ("devbox", true)])
        #expect(two?.text == "2 hubs offline")
        #expect(two?.detail == "draugelis is offline. Its tasks show once herder reaches it again.\n"
            + "devbox is offline. These are its tasks as it last listed them.")
    }

    @Test func eachTaskGoesInItsColumnAndNeedsYouOverlaysTheStages() {
        let board = TaskBoard(TaskFixtures.cards(), projectId: nil, areaId: nil, query: "")
        #expect(Set(titles(board.column(.needsYou))) == ["Pick the refund policy for annual plans",
                                                         "Hotel card spacing on iPhone", "Retry webhooks with backoff"])
        #expect(Set(titles(board.column(.toDo))) == ["Write the onboarding email copy", "Export bookings as CSV"])
        #expect(Set(titles(board.column(.working))) == ["Add a dark mode toggle", "Upgrade the payments SDK",
                                                        "Summarise last week's support tickets", "Translate the settings page"])
        #expect(titles(board.column(.checking)) == ["Search results show prices"])
        // Done holds today's only; the earlier ones are behind All done. Dropped tasks and items
        // closed in their tracker don't show.
        #expect(titles(board.column(.done)) == ["Fix the login redirect"])
        #expect(titles(board.olderDone) == ["Rotate the staging keys"])
        #expect(!board.cards.contains { $0.title == "Try another font" || $0.title == "Move the blog to the new host" })
        #expect(TaskBoard.status(board.counts()) == "3 need you · 4 working · 1 checking")
    }

    @Test func toDosFromUnlinkedBasecampProjectsShowOnlyWithTheToggle() {
        // Assigned to the person in a Basecamp project no herder project is linked to; the
        // agent's items, the person's in linked projects and Jira's always show.
        let unlinked = [
            TaskFixtures.task(.basecamp, "7101", "Order the team lunch", .assignedToMe, project: nil, .new),
            TaskFixtures.task(.basecamp, "7102", "Renew the domain", .assignedToMe, project: nil, .failed),
            TaskFixtures.task(.basecamp, "7103", "Update the price list", .assignedToMe, project: nil, .running),
        ]
        let jira = TaskFixtures.task(.jira, "OPS-4", "Rotate the VPN keys", .assignedToMe, project: nil, .new)
        let items = TaskFixtures.items() + unlinked + [jira]
        let hidden = TaskBoard(TaskFixtures.cards(items: items), projectId: nil, areaId: nil, query: "")
        #expect(titles(hidden.column(.toDo)).sorted() == ["Export bookings as CSV", "Rotate the VPN keys",
                                                          "Write the onboarding email copy"])
        #expect(hidden.counts()[.toDo] == 3)
        #expect(hidden.counts()[.needsYou] == 3)
        #expect(hidden.counts()[.working] == 4)
        let shown = TaskBoard(TaskFixtures.cards(items: items, showsUnlinked: true), projectId: nil, areaId: nil, query: "")
        #expect(titles(shown.column(.toDo)).sorted() == ["Export bookings as CSV", "Order the team lunch",
                                                         "Renew the domain", "Rotate the VPN keys",
                                                         "Write the onboarding email copy"])
        #expect(shown.counts()[.toDo] == 5)
        #expect(shown.counts()[.needsYou] == 3)
        #expect(shown.counts()[.working] == 5)
        #expect(TaskBoard.status(hidden.counts()) == "3 need you · 4 working · 1 checking")
        #expect(TaskBoard.status(shown.counts()) == "3 need you · 5 working · 1 checking")
    }

    @Test func anItemATaskCompletesShowsOnlyAsThatTask() {
        let cards = TaskFixtures.cards()
        #expect(!cards.contains { $0.title == "Summarise support tickets" })
        // Once that task is dropped the item shows again, new, with Start.
        var entries = TaskFixtures.entries()
        entries[entries.count - 1].spec.status = .dropped
        let item = TaskFixtures.cards(entries: entries).first { $0.title == "Summarise support tickets" }
        #expect(item?.isNew == true)
        #expect(item?.column == .toDo)
        // An item whose run is a native task (`entry_id`) shows as that task too.
        let started = TaskFixtures.task(.jira, "WEB-90", "Started", .assignedToMe, project: TaskFixtures.web, .running,
                                        entry: "e-working")
        #expect(!TaskFixtures.cards(items: [started]).contains { $0.title == "Started" })
        // Unless that task is dropped, or this ledger doesn't hold it (another person's): then
        // the item shows, so nothing is lost.
        let afterDrop = TaskFixtures.task(.jira, "WEB-91", "After drop", .assignedToMe, project: TaskFixtures.web, .running,
                                          entry: "e-dropped")
        let elsewhere = TaskFixtures.task(.jira, "WEB-92", "Elsewhere", .assignedToMe, project: TaskFixtures.web, .running,
                                          entry: "e-someone-elses")
        let shown = TaskFixtures.cards(items: [afterDrop, elsewhere])
        #expect(shown.first { $0.title == "After drop" }?.column == .working)
        #expect(shown.first { $0.title == "Elsewhere" }?.column == .working)
    }

    @Test func aFailedRunIsNotNewButStartsAgain() {
        let failed = TaskFixtures.task(.jira, "WEB-93", "Failed run", .assignedToMe, project: TaskFixtures.web, .failed)
        let card = TaskFixtures.cards(items: [failed]).first { $0.title == "Failed run" }
        #expect(card?.column == .toDo)
        #expect(card?.isNew == false)
        #expect(card?.startable == true)
        #expect(TaskFixtures.cards().first { $0.title == "Export bookings as CSV" }?.startable == true)
    }

    @Test func allDonePutsTheEarlierDoneTasksOnTheBoard() {
        let board = TaskBoard(TaskFixtures.cards(), projectId: nil, areaId: nil, query: "", allDone: true)
        #expect(Set(titles(board.column(.done))) == ["Fix the login redirect", "Rotate the staging keys"])
        #expect(board.olderDone.count == 1)
        // In its lane, too, as lanes show.
        let lanes = board.lanes(.byProject, areas: [], projectName: { $0 })
        #expect(lanes.contains { titles($0.cards[.done]).contains("Rotate the staging keys") })
    }

    @Test func aNativeTaskTakesItsProjectFromItsAreaElseItsMainSession() {
        let cards = TaskFixtures.cards()
        #expect(cards.first { $0.id == "h-hub/e-open" }?.projectId == TaskFixtures.web)
        #expect(cards.first { $0.id == "h-hub/e-native" }?.projectId == TaskFixtures.api)
        let none = TaskFixtures.cards(sessionProject: { _ in nil }).first { $0.id == "h-hub/e-native" }
        #expect(none?.projectId == nil)
    }

    @Test func oneProjectRunsInLanesByAreaInTheProjectsOrder() {
        let board = TaskBoard(TaskFixtures.cards(), projectId: TaskFixtures.web, areaId: nil, query: "")
        let lanes = board.lanes(.byArea, areas: TaskFixtures.areas, projectName: name)
        // The archived Growth has no lane.
        #expect(lanes.map(\.title) == ["Support", "Design", "Bugs", "Features"])
        #expect(titles(lanes[1].cards[.needsYou]) == ["Hotel card spacing on iPhone"])
        #expect(titles(lanes[1].cards[.working]) == ["Add a dark mode toggle"])
        #expect(titles(lanes[3].cards[.toDo]).sorted() == ["Export bookings as CSV", "Write the onboarding email copy"])
        // A task with no area gets a lane of its own, last.
        var entries = TaskFixtures.entries()
        entries.append(TaskFixtures.entry("e-loose", "Loose end", .open, sessions: [TaskFixtures.session("s-web")]))
        let loose = TaskBoard(TaskFixtures.cards(entries: entries, sessionProject: { $0 == "s-web" ? TaskFixtures.web : nil }),
                              projectId: TaskFixtures.web, areaId: nil, query: "")
            .lanes(.byArea, areas: TaskFixtures.areas, projectName: name)
        #expect(loose.last?.title == "No area")
        #expect(titles(loose.last?.cards[.toDo]) == ["Loose end"])
    }

    @Test func allProjectsRunInLanesByProjectByNameWithNoProjectLast() {
        var entries = TaskFixtures.entries()
        entries.append(TaskFixtures.entry("e-nowhere", "Book the offsite", .open))
        let board = TaskBoard(TaskFixtures.cards(entries: entries), projectId: nil, areaId: nil, query: "")
        let lanes = board.lanes(.byProject, areas: [], projectName: name)
        #expect(lanes.map(\.title) == ["api", "web", "No project"])
        #expect(Set(titles(lanes[0].cards[.working])) == ["Summarise last week's support tickets", "Translate the settings page"])
        #expect(titles(lanes[2].cards[.toDo]) == ["Book the offsite"])
        // Without lanes, one lane holds every card.
        #expect(board.lanes(.none, areas: [], projectName: name).map(\.count) == [board.cards.count])
    }

    @Test func anAreaFiltersTheBoardAndTheBarCountsEachArea() {
        let cards = TaskFixtures.cards()
        let design = TaskBoard(cards, projectId: TaskFixtures.web, areaId: "a-design", query: "")
        #expect(Set(titles(design.cards)) == ["Hotel card spacing on iPhone", "Add a dark mode toggle"])
        let inProject = TaskBoard(cards, projectId: TaskFixtures.web, areaId: nil, query: "").cards
        let counts = TaskBoard.areaCounts(inProject)
        #expect(counts["a-design"] == 2)
        #expect(counts["a-bugs"] == 3)
        // Search finds a card by its title, its area's name or its ask.
        let found = TaskBoard(cards, projectId: nil, areaId: nil, query: "pro rata")
        #expect(titles(found.cards) == ["Pick the refund policy for annual plans"])
        let byArea = TaskBoard(cards, projectId: nil, areaId: nil, query: "design", names: { card in
            card.areaId == "a-design" ? ["Design"] : []
        })
        #expect(Set(titles(byArea.cards)) == ["Hotel card spacing on iPhone", "Add a dark mode toggle"])
    }

    @Test func aNeedsYouCardSaysTheAskWithOneButtonAndOnlyFailedChecksAreRed() {
        let cards = TaskFixtures.cards()
        let line = { (id: String) in cards.first { $0.id == "h-hub/\(id)" }?.needsYou.map(CardWords.needsYou) }
        #expect(line("e-question")?.text == "Asks: Refund in full within 30 days, or pro rata?")
        #expect(line("e-question")?.action == "Answer")
        #expect(line("e-failed")?.text == "Checks failed twice · padding 12 pt, spec 16 pt")
        #expect(line("e-failed")?.red == true)
        #expect(line("e-failed")?.action == "Review")
        #expect(line("e-merge")?.text == "Checks passed 2 of 2 · ready to merge")
        #expect(line("e-merge")?.action == "Merge")
        #expect(line("e-merge")?.red == false)
        #expect(CardWords.needsYou(.needsPerson(criterion: "The alert reads well", evidence: nil)).text
            == "Needs your call: The alert reads well")
        #expect(CardWords.needsYou(.stalled).text == "Stalled: the agent stopped coming back to it")
        #expect(CardWords.needsYou(.question(question: nil)).text == "Asks you a question")
        // A card's checks come from the core: 2 of 3 passed.
        #expect(cards.first { $0.id == "h-hub/e-checking" }?.checks.map(CardWords.passed) == "2 of 3 passed")
        #expect(cards.first { $0.id == "h-hub/e-open" }?.checks == nil)
    }

    @Test func aCardsPlaceDropsWhatItsLaneSays() {
        #expect(CardWords.place(project: "web", area: "Design", lanes: .none, oneProject: false) == "web · Design")
        #expect(CardWords.place(project: "web", area: "Design", lanes: .byProject, oneProject: false) == "Design")
        #expect(CardWords.place(project: "web", area: "Design", lanes: .byArea, oneProject: true) == "")
        #expect(CardWords.place(project: "web", area: "Design", lanes: .none, oneProject: true) == "Design")
        #expect(CardWords.new(TaskRef(tracker: .basecamp, taskId: "1", url: "")) == "New from Basecamp")
        #expect(CardWords.new(TaskRef(tracker: .jira, taskId: "WEB-88", url: "")) == "New from Jira · WEB-88")
    }

    /// The board with the onboarding copy at `status`, in lanes by area.
    private func lanes(_ status: LedgerStatus, goal: String = "Write the onboarding email copy",
                       extra: [LedgerEntry] = []) -> [BoardLane] {
        var entries = TaskFixtures.entries().map { entry in
            entry.entryId == "e-open" ? TaskFixtures.entry("e-open", goal, status, area: "a-features") : entry
        }
        entries += extra
        return TaskBoard(TaskFixtures.cards(entries: entries), projectId: TaskFixtures.web, areaId: nil, query: "")
            .lanes(.byArea, areas: TaskFixtures.areas, projectName: name)
    }

    @Test func aCardKeepsItsTasksIdAcrossAStageChange() {
        let before = lanes(.open), after = lanes(.active)
        let card = { (lanes: [BoardLane], column: BoardColumn) in
            lanes.flatMap { $0.cards[column] ?? [] }.first { $0.title == "Write the onboarding email copy" }
        }
        #expect(card(before, .toDo)?.id == "h-hub/e-open")
        #expect(card(after, .working)?.id == "h-hub/e-open")
        #expect(BoardPlaces(after).moves(since: BoardPlaces(before)) == ["h-hub/e-open": "area/a-features/working"])
    }

    @MainActor @Test func onlyACardMovingToAnotherPlaceAnimatesTheBoard() {
        let moves = BoardMoves()
        let scope = AnyHashable("web")
        #expect(moves.see(BoardPlaces(lanes(.open)), scope: scope) == 0)
        // A refresh that changes a card but moves none, and a card arriving: no animation.
        #expect(moves.see(BoardPlaces(lanes(.open, goal: "Write the welcome email")), scope: scope) == 0)
        let arrived = [TaskFixtures.entry("e-new", "Fix the footer", .open, area: "a-bugs")]
        #expect(moves.see(BoardPlaces(lanes(.open, extra: arrived)), scope: scope) == 0)
        // What the board shows changing, even with a card in another place: none either.
        #expect(moves.see(BoardPlaces(lanes(.active, extra: arrived)), scope: AnyHashable("web, all done")) == 0)
        // A card moving column: the board animates, and draws it above the cards it passes.
        #expect(moves.see(BoardPlaces(lanes(.checking, extra: arrived)), scope: AnyHashable("web, all done")) == 1)
        #expect(moves.origins == ["h-hub/e-open": "area/a-features/working"])
        #expect(moves.arrivals == ["area/a-features/checking"])
        #expect(moves.see(BoardPlaces(lanes(.checking, extra: arrived)), scope: AnyHashable("web, all done")) == 1)
    }

    @Test func aMoveSlidesWithoutOvershootAndCrossfadesUnderReduceMotion() {
        #expect(Motion.move(reduceMotion: false) == .spring(response: 0.35, dampingFraction: 0.9))
        #expect(Motion.move(reduceMotion: true) == Motion.crossfade)
        #expect(Motion.crossfade == .easeInOut(duration: 0.25))
    }

    @Test func eachStateHasItsWordAndStartWaitsForARunToEnd() {
        let states: [Herder.TaskState] = [.new, .queued, .running, .prOpen, .failed, .closedInTracker]
        #expect(states.map { TaskWords.state($0).text } == ["New", "Queued", "Working", "PR open", "Failed", "Closed in tracker"])
        #expect(states.filter(TaskWords.startable) == [.new, .prOpen, .failed, .closedInTracker])
        #expect(states.map(TaskBoard.stage) == [.toDo, .working, .working, .working, .toDo, nil])
    }

    @Test func aRefusalSaysWhyInASentence() {
        #expect(TaskWords.startError(title: "Fix it", why: "Jira task WEB-1 is already running")
            == "Couldn’t start “Fix it”. Jira task WEB-1 is already running.")
        #expect(TaskWords.failed("send it back", why: "the task is not checking")
            == "Couldn’t send it back. The task is not checking.")
    }

    /// Hubs that answer the task commands and record what they were sent: `h-hub` lists the
    /// fixtures, `old-hub` is too old for tasks, `down-hub` fails.
    @MainActor final class Hubs {
        var sent: [(HostId, CommandBody)] = []
        var items = TaskFixtures.items()
        var entries = TaskFixtures.entries()

        func send(_ hub: HostId, _ command: CommandBody) throws -> CommandResult {
            sent.append((hub, command))
            if hub == "old-hub" {
                throw HerderError.Rejected(info: ErrorInfo(code: .badRequest, message: "unknown variant `list_ledger`, expected one of `send`"))
            }
            if hub == "down-hub" {
                throw HerderError.Rejected(info: ErrorInfo(code: .internal, message: "the hub is restarting"))
            }
            switch command {
            case .listTasks:
                return .tasks(tasks: items)
            case .listLedger:
                return .ledger(entries: entries)
            case .listProjectAreas(let project):
                return .projectAreas(projectId: project, areas: project == TaskFixtures.web ? TaskFixtures.areas : [])
            case .startTask(_, let taskId, let projectId):
                guard let index = items.firstIndex(where: { $0.task.taskId == taskId }) else {
                    throw HerderError.Rejected(info: ErrorInfo(code: .notFound, message: "no task \(taskId)"))
                }
                if items[index].state == .running {
                    throw HerderError.Rejected(info: ErrorInfo(code: .conflict, message: "it is already running"))
                }
                items[index].state = .queued
                items[index].projectId = items[index].projectId ?? projectId
                return .task(task: items[index])
            case .replyToTask(let entryId, _, let sendBack):
                guard let index = entries.firstIndex(where: { $0.entryId == entryId }) else {
                    throw HerderError.Rejected(info: ErrorInfo(code: .notFound, message: "no task"))
                }
                if sendBack {
                    guard entries[index].spec.status == .checking else {
                        throw HerderError.Rejected(info: ErrorInfo(code: .badRequest, message: "the task is not checking"))
                    }
                    entries[index].spec.status = .active
                }
                entries[index].checkFailures = 0
                return .ledgerEntry(entry: entries[index])
            case .putLedgerEntry(let entryId, let spec):
                guard let index = entries.firstIndex(where: { $0.entryId == entryId }) else {
                    throw HerderError.Rejected(info: ErrorInfo(code: .notFound, message: "no task"))
                }
                entries[index].spec = spec
                return .ledgerEntry(entry: entries[index])
            case .changeProjectArea(let project, .add(let name)):
                return .projectAreas(projectId: project, areas: TaskFixtures.areas + [TaskFixtures.area("a-new", name)])
            default:
                return .applied
            }
        }
    }

    @MainActor @Test func theHubsAreAskedForTasksItemsAndAreas() async throws {
        let hubs = Hubs()
        let model = FleetTasks()
        await model.refresh(hubs: ["h-hub", "old-hub", "down-hub"], projects: [TaskFixtures.web]) { try hubs.send($0, $1) }
        #expect(model.entries(hubs: ["h-hub", "old-hub", "down-hub"]).count == TaskFixtures.entries().count)
        #expect(model.tasks(hubs: ["h-hub"]).count == 4)
        #expect(model.areas[AreaKey(hub: "h-hub", projectId: TaskFixtures.web)]?.count == 5)
        // A hub too old for them has none; one that fails says why.
        #expect(model.failure(hub: "old-hub") == nil)
        #expect(model.failure(hub: "down-hub") == "the hub is restarting")
        // The badge counts what needs the person: a question, failed checks, ready to merge.
        #expect(model.needsYou(hubs: ["h-hub"]) == 3)
    }

    @MainActor @Test func startSendsStartTaskToTheItemsHub() async throws {
        let hubs = Hubs()
        let model = FleetTasks()
        let send: FleetTasks.Send = { try hubs.send($0, $1) }
        await model.refresh(hubs: ["h-hub"], projects: [], send: send)
        let item = try #require(model.tasks(hubs: ["h-hub"]).first { $0.task.task.taskId == "WEB-88" })
        try await model.start(item, projectId: nil, send: send)
        let last = try #require(hubs.sent.last)
        #expect(last.0 == "h-hub")
        guard case .startTask(let tracker, let taskId, nil) = last.1 else {
            Issue.record("Start sent \(last.1)")
            return
        }
        #expect(tracker == .jira)
        #expect(taskId == "WEB-88")
        #expect(model.tasks(hubs: ["h-hub"]).first { $0.task.task.taskId == "WEB-88" }?.task.state == .queued)
        #expect(model.starting.isEmpty)
        // A refusal is thrown, for the board to say.
        let running = try #require(model.tasks(hubs: ["h-hub"]).first { $0.task.task.taskId == "7006" })
        await #expect(throws: HerderError.self) { try await model.start(running, projectId: nil, send: send) }
    }

    @MainActor @Test func sendBackRepliesWithSendBackAndAnswerWithout() async throws {
        let hubs = Hubs()
        let model = FleetTasks()
        let send: FleetTasks.Send = { try hubs.send($0, $1) }
        await model.refresh(hubs: ["h-hub"], projects: [], send: send)
        let checking = try #require(model.entries(hubs: ["h-hub"]).first { $0.entry.entryId == "e-checking" })
        try await model.reply(checking, text: "  The prices are cut off on iPhone \n", sendBack: true, send: send)
        guard case .replyToTask("e-checking", "The prices are cut off on iPhone", true)? = hubs.sent.last?.1 else {
            Issue.record("Send back sent \(String(describing: hubs.sent.last?.1))")
            return
        }
        // The board shows the task the hub answered with: back to Working.
        let back = model.entries(hubs: ["h-hub"]).first { $0.entry.entryId == "e-checking" }
        #expect(back?.entry.spec.status == .active)
        // Answering a question is a plain reply.
        let question = try #require(model.entries(hubs: ["h-hub"]).first { $0.entry.entryId == "e-question" })
        try await model.reply(question, text: "Pro rata", sendBack: false, send: send)
        guard case .replyToTask("e-question", "Pro rata", false)? = hubs.sent.last?.1 else {
            Issue.record("Answer sent \(String(describing: hubs.sent.last?.1))")
            return
        }
        // Sending back a task that is not checking is refused.
        let open = try #require(model.entries(hubs: ["h-hub"]).first { $0.entry.entryId == "e-open" })
        await #expect(throws: HerderError.self) { try await model.reply(open, text: "no", sendBack: true, send: send) }
    }

    @MainActor @Test func movingATaskReadsItAfreshAndPutsBackOnlyItsArea() async throws {
        let hubs = Hubs()
        let model = FleetTasks()
        let send: FleetTasks.Send = { try hubs.send($0, $1) }
        await model.refresh(hubs: ["h-hub"], projects: [], send: send)
        let shown = try #require(model.entries(hubs: ["h-hub"]).first { $0.entry.entryId == "e-checking" })
        // The agent changed the goal since the board listed it.
        hubs.entries[hubs.entries.firstIndex { $0.entryId == "e-checking" }!].spec.goal = "Search results show prices in euros"
        try await model.move(shown, to: "a-bugs", send: send)
        guard case .putLedgerEntry("e-checking", let spec)? = hubs.sent.last?.1 else {
            Issue.record("Move sent \(String(describing: hubs.sent.last?.1))")
            return
        }
        #expect(spec.area == "a-bugs")
        #expect(spec.goal == "Search results show prices in euros")
        #expect(spec.criteria.count == 3)
        #expect(spec.checks && spec.tasks)
    }

    @MainActor @Test func anOwnersNewAreaKeepsTheAreasTheHubAnswers() async throws {
        let hubs = Hubs()
        let model = FleetTasks()
        let key = AreaKey(hub: "h-hub", projectId: TaskFixtures.web)
        try await model.change(key, .add(name: "Infra")) { try hubs.send($0, $1) }
        #expect(model.areas[key]?.last?.name == "Infra")
        // A drop goes by the hub's position, archived areas counted.
        let areas = TaskFixtures.areas + [TaskFixtures.area("a-infra", "Infra")]
        #expect(AreaWords.position(of: "a-infra", in: areas) == 5)
        #expect(AreaWords.link(.basecampList(listId: "l1")) { $0 == "l1" ? "Support" : nil } == "Basecamp to-do list — Support")
        #expect(AreaWords.link(.jiraLabel(name: "ui")) { _ in nil } == "Jira label — ui")
    }
}
