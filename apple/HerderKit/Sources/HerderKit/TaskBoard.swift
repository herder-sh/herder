import Foundation
import Herder

// The Tasks board's model (docs/specs/agent-todos.md, "Decided in P43.5"): which card goes in
// which column and lane, and what each says. It reads the stage, the check count and Needs you
// from the client core (`task_stage`, `task_check_count`, `task_needs_you`) and never works them
// out again; the words are the app's.

/// A column of the board, left to right. Needs you is an overlay on the stages: a task that
/// needs its person shows there rather than in its stage's column.
enum BoardColumn: String, CaseIterable, Identifiable, Hashable {
    case needsYou, toDo, working, checking, done

    var id: Self { self }

    var title: String {
        switch self {
        case .needsYou: "Needs you"
        case .toDo: "To do"
        case .working: "Working"
        case .checking: "Checking"
        case .done: "Done today"
        }
    }

    /// The stage columns, as the iPhone's stage control shows them one at a time.
    static let stages: [BoardColumn] = [.toDo, .working, .checking, .done]

    /// Its name in the iPhone's stage control, where Done is not only today's.
    var short: String { self == .done ? "Done" : title }
}

/// How the board's lanes run: none, one per area of the project shown, or one per project.
enum BoardLanes: Hashable {
    case none, byArea, byProject
}

/// One card of the board: a native task, a tracker item no native task completes, or a
/// session's pending ask no task on the board names.
struct BoardCard: Identifiable {
    enum Source {
        case task(HubEntry)
        case item(HubTask)
        /// A pending ask of a session no task on the board names (`docs/specs/asks.md`).
        case ask(HubAsk)
    }

    let source: Source
    let id: String
    let hub: HostId
    let title: String
    /// The stage column it belongs to; `nil` for what the board doesn't show (a dropped task,
    /// an item closed in its tracker).
    let stage: Herder.TaskStage?
    /// What it needs from its person; `nil` while nothing.
    let needsYou: Herder.NeedsYou?
    /// Its herder project: a tracker item's own; a native task's area's, else its main
    /// session's. `nil` for "No project".
    let projectId: ProjectId?
    let areaId: AreaId?
    /// Its checks passed of total; `nil` while it has no criteria.
    let checks: CheckCount?
    /// The tracker its mark shows: an item's own, or the item a native task completes.
    let tracker: Tracker?
    /// When it last changed; `nil` for a tracker item, which says none.
    let updatedAt: Date?
    /// The hub's pending ask it shows, answered in place: it puts the card in Needs you, in
    /// place of its `needsYou` line.
    var ask: HubAsk?

    var column: BoardColumn? {
        if ask != nil || needsYou != nil { return .needsYou }
        switch stage {
        case .toDo: return .toDo
        case .working: return .working
        case .checking: return .checking
        case .done: return .done
        case nil: return nil
        }
    }

    /// A tracker item not started yet: "New from Basecamp", with Start.
    var isNew: Bool {
        if case .item(let item) = source { return item.task.state == .new }
        return false
    }

    /// A tracker item Start takes up: a new one, or one whose run failed.
    var startable: Bool {
        if case .item(let item) = source { return TaskWords.startable(item.task.state) && stage == .toDo }
        return false
    }

    /// Whether it opens a task page: a session's own ask opens its session instead.
    var opensPage: Bool {
        if case .ask = source { return false }
        return true
    }

    var entry: HubEntry? {
        if case .task(let entry) = source { return entry }
        return nil
    }

    var item: HubTask? {
        if case .item(let item) = source { return item }
        return nil
    }
}

/// A lane of the board: an area or a project, with its cards in each column.
struct BoardLane: Identifiable {
    let id: String
    let title: String
    let cards: [BoardColumn: [BoardCard]]

    var count: Int { cards.values.reduce(0) { $0 + $1.count } }
}

/// The board as it shows: its cards, sorted into columns and lanes.
struct TaskBoard {
    /// The cards shown, filtered by project, area and search.
    let cards: [BoardCard]
    /// Done tasks that aren't today's: "Show N more · All done" counts them; `allDone` puts
    /// them in `cards` too.
    let olderDone: [BoardCard]

    /// The cards of every hub: each native task the board shows, and each tracker item no task
    /// that isn't dropped completes (one a task completes shows only as that task's reference).
    /// A native task's project is its area's, else its main session's. Each of `asks` goes on
    /// the card of the task it names, one ask a card, else on a card of its own for the session
    /// that asks. An item assigned to the person in a Basecamp project no herder project is
    /// linked to shows only with `showsUnlinked` (`TaskBoardView.unlinkedKey`).
    static func cards(entries: [HubEntry], items: [HubTask], areas: [AreaKey: [ProjectArea]],
                      asks: [HubAsk] = [], showsUnlinked: Bool = false,
                      facts: (HubEntry) -> TaskFacts = { TaskFacts($0.entry) },
                      sessionProject: (SessionId) -> ProjectId?) -> [BoardCard] {
        var areaProject: [AreaId: ProjectId] = [:]
        for (key, list) in areas {
            for area in list { areaProject[area.areaId] = key.projectId }
        }
        var tasks = entries.map { entry -> BoardCard in
            let spec = entry.entry.spec
            let read = facts(entry)
            let checks = read.checks
            let project = spec.area.flatMap { areaProject[$0] } ?? spec.sessions.first.flatMap { sessionProject($0.sessionId) }
            return BoardCard(source: .task(entry), id: entry.id, hub: entry.hub, title: spec.goal,
                             stage: read.stage, needsYou: read.needsYou,
                             projectId: project, areaId: spec.area, checks: checks.total > 0 ? checks : nil,
                             tracker: completes(entry.entry).first?.tracker,
                             updatedAt: Timestamp.date(entry.entry.updatedAt))
        }
        // A task the board shows takes its item up: the one the item names, or one that
        // completes it. A dropped task, or one this ledger doesn't hold, leaves the item showing.
        let live = tasks.compactMap { card in card.stage == nil ? nil : card.entry }
        let liveIds = Set(live.map { $0.entry.entryId })
        let completed = live.flatMap { completes($0.entry) }
        let shown = items.filter { item in
            (showsUnlinked || !isUnlinked(item.task))
                && !(item.task.entryId.map(liveIds.contains) ?? false)
                && !completed.contains { $0.tracker == item.task.task.tracker && $0.taskId == item.task.task.taskId }
        }
        var own: [BoardCard] = []
        for ask in asks {
            if let entry = ask.ask.entryId,
               let index = tasks.firstIndex(where: {
                   $0.ask == nil && $0.stage != nil && $0.hub == ask.hub && $0.entry?.entry.entryId == entry
               }) {
                tasks[index].ask = ask
            } else {
                own.append(BoardCard(source: .ask(ask), id: "ask/\(ask.id)", hub: ask.hub, title: ask.title, stage: nil,
                                     needsYou: nil, projectId: ask.ask.projectId.isEmpty ? nil : ask.ask.projectId,
                                     areaId: nil, checks: nil, tracker: nil, updatedAt: ask.askedAt, ask: ask))
            }
        }
        return own + tasks + shown.map { item in
            BoardCard(source: .item(item), id: item.id, hub: item.hub, title: item.task.title, stage: stage(item.task.state),
                      needsYou: nil, projectId: item.task.projectId, areaId: item.task.areaId, checks: nil,
                      tracker: item.task.task.tracker, updatedAt: nil)
        }
    }

    /// Whether `task` is assigned to the person in a Basecamp project no herder project is
    /// linked to (docs/specs/agent-todos.md, "Decided in P43.9"). Jira's are never hidden.
    static func isUnlinked(_ task: TrackerTask) -> Bool {
        task.task.tracker == .basecamp && task.section == .assignedToMe && task.projectId == nil
    }

    /// The tracker items a native task completes.
    static func completes(_ entry: LedgerEntry) -> [TaskRef] {
        entry.spec.refs.compactMap { ref in
            if ref.role == .completes, case .task(let task) = ref.target { return task }
            return nil
        }
    }

    /// A tracker item's stage: To do until it is started (and again once its run failed),
    /// Working while it runs or has its pull request open; none once closed in its tracker.
    static func stage(_ state: Herder.TaskState) -> Herder.TaskStage? {
        switch state {
        case .new, .failed: .toDo
        case .queued, .running, .prOpen: .working
        case .closedInTracker: nil
        }
    }

    /// The board of `cards` in `projectId` (every project for nil) and `areaId` (every area for
    /// nil) that `query` finds, Done holding today's only unless `allDone`.
    init(_ cards: [BoardCard], projectId: ProjectId?, areaId: AreaId?, query: String, allDone: Bool = false,
         names: (BoardCard) -> [String] = { _ in [] }, now: Date = .now, calendar: Calendar = .current) {
        let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let found = cards.filter { card in
            card.column != nil
                && (projectId == nil || card.projectId == projectId)
                && (areaId == nil || card.areaId == areaId)
                && (query.isEmpty || Self.matches(card, query, names: names(card)))
        }
        let today = { (card: BoardCard) in card.updatedAt.map { calendar.isDate($0, inSameDayAs: now) } ?? false }
        self.cards = found.filter { allDone || $0.column != .done || today($0) }
        olderDone = found.filter { $0.column == .done && !today($0) }.sorted(by: Self.newest)
    }

    /// Whether `query` finds `card`: in its title, its ask, or `names` (its project's and
    /// area's).
    static func matches(_ card: BoardCard, _ query: String, names: [String]) -> Bool {
        ([card.title, card.ask?.line ?? ""] + names + [card.needsYou.map { CardWords.needsYou($0).text } ?? ""])
            .contains { $0.localizedCaseInsensitiveContains(query) }
    }

    /// The last changed first; tracker items, which say no time, after the tasks, in their
    /// hub's order.
    private static func newest(_ a: BoardCard, _ b: BoardCard) -> Bool {
        (a.updatedAt ?? .distantPast) > (b.updatedAt ?? .distantPast)
    }

    /// The cards of `column`, the last changed first.
    func column(_ column: BoardColumn) -> [BoardCard] {
        Self.sorted(cards.filter { $0.column == column })
    }

    /// The cards with a pending ask first, the newest ask first; then the last changed first.
    private static func sorted(_ cards: [BoardCard]) -> [BoardCard] {
        // A stable sort, so items keep their hub's order.
        cards.enumerated().sorted { a, b in
            if (a.element.ask == nil) != (b.element.ask == nil) { return a.element.ask != nil }
            let (x, y) = (a.element.ask?.askedAt ?? a.element.updatedAt ?? .distantPast,
                          b.element.ask?.askedAt ?? b.element.updatedAt ?? .distantPast)
            return x != y ? x > y : a.offset < b.offset
        }.map(\.element)
    }

    /// How many cards each column holds.
    func counts() -> [BoardColumn: Int] {
        Dictionary(grouping: cards, by: { $0.column ?? .toDo }).mapValues(\.count)
    }

    /// The lanes: one per area of `areas` that isn't archived, in their order, after
    /// "Sessions" for the sessions' own asks and before "No area" when a card has none (or one
    /// that is archived); or one per project with cards, by name,
    /// "No project" last.
    func lanes(_ lanes: BoardLanes, areas: [ProjectArea], projectName: (ProjectId) -> String) -> [BoardLane] {
        let columns = { (cards: [BoardCard]) in
            Dictionary(grouping: cards, by: { $0.column ?? .toDo }).mapValues(Self.sorted)
        }
        switch lanes {
        case .none:
            return [BoardLane(id: "all", title: "", cards: columns(cards))]
        case .byArea:
            let live = areas.filter { !$0.archived }
            var result = live.map { area in
                BoardLane(id: "area/\(area.areaId)", title: area.name, cards: columns(cards.filter { $0.areaId == area.areaId }))
            }
            // A session's own ask has no area: its lane leads, so it isn't under the rest.
            let asking = cards.filter { !$0.opensPage }
            if !asking.isEmpty { result.insert(BoardLane(id: "asks", title: "Sessions", cards: columns(asking)), at: 0) }
            let rest = cards.filter { card in card.opensPage && !live.contains { $0.areaId == card.areaId } }
            if !rest.isEmpty { result.append(BoardLane(id: "area/none", title: "No area", cards: columns(rest))) }
            return result
        case .byProject:
            let projects = Set(cards.compactMap(\.projectId)).sorted { a, b in
                projectName(a).localizedCaseInsensitiveCompare(projectName(b)) == .orderedAscending
            }
            var result = projects.map { project in
                BoardLane(id: "project/\(project)", title: projectName(project),
                          cards: columns(cards.filter { $0.projectId == project }))
            }
            let rest = cards.filter { $0.projectId == nil }
            if !rest.isEmpty { result.append(BoardLane(id: "project/none", title: "No project", cards: columns(rest))) }
            return result
        }
    }

    /// The cards in the order the arrow keys move through them: column by column, as `lanes`
    /// shows them, top to bottom.
    func order(_ lanes: [BoardLane]) -> [[BoardCard]] {
        BoardColumn.allCases.map { column in lanes.flatMap { $0.cards[column] ?? [] } }
    }

    /// The header's live sentence: "2 need you · 4 working · 1 checking".
    static func status(_ counts: [BoardColumn: Int]) -> String {
        var parts: [String] = []
        if let n = counts[.needsYou], n > 0 { parts.append("\(n) need\(n == 1 ? "s" : "") you") }
        if let n = counts[.working], n > 0 { parts.append("\(n) working") }
        if let n = counts[.checking], n > 0 { parts.append("\(n) checking") }
        if parts.isEmpty, let n = counts[.toDo], n > 0 { parts.append("\(n) to do") }
        return parts.isEmpty ? "Nothing under way" : parts.joined(separator: " · ")
    }

    /// How many of `cards` each area holds, for the area bar.
    static func areaCounts(_ cards: [BoardCard]) -> [AreaId: Int] {
        Dictionary(grouping: cards.compactMap(\.areaId), by: { $0 }).mapValues(\.count)
    }
}

/// Where each card of a board is, by its task's id: its lane and column.
struct BoardPlaces: Equatable {
    private(set) var places: [String: String] = [:]

    init(_ lanes: [BoardLane]) {
        for lane in lanes {
            for (column, cards) in lane.cards {
                for card in cards { places[card.id] = Self.place(lane: lane.id, column: column) }
            }
        }
    }

    /// A lane's column, as `places` names it.
    static func place(lane: String, column: BoardColumn) -> String { "\(lane)/\(column.rawValue)" }

    /// The cards that were on `old` too and are somewhere else now, with their new places.
    func moves(since old: BoardPlaces) -> [String: String] {
        places.filter { id, place in old.places[id].map { $0 != place } ?? false }
    }
}

/// What tells the board to animate: a count that goes up only when a card shown before and
/// now is in another lane or column. A refresh that moves nothing, a card arriving or leaving
/// the board, and a change of what the board shows (`scope`: project, area, search, lanes, the
/// Done fold) leave it, so they draw without animating.
@MainActor final class BoardMoves {
    private var last: (places: BoardPlaces, scope: AnyHashable)?
    /// How many moves the board has seen.
    private(set) var count = 0
    /// The cards of the last move, by id, with the places they left; and the places they went
    /// to, drawn above the cards they pass over.
    private(set) var origins: [String: String] = [:]
    private(set) var arrivals: Set<String> = []

    /// Notes the board's `places` and returns `count`, one more when a card moved.
    @discardableResult
    func see(_ places: BoardPlaces, scope: AnyHashable) -> Int {
        if let last, last.scope == scope, last.places != places {
            let moves = places.moves(since: last.places)
            if !moves.isEmpty {
                count += 1
                origins = last.places.places.filter { moves[$0.key] != nil }
                arrivals = Set(moves.values)
            }
        }
        last = (places, scope)
        return count
    }
}

/// What a card and a task page say.
enum CardWords {
    /// A Needs-you card's one line: its glyph, whether the glyph is red (only for failed
    /// checks), the ask, and its one quiet button's title.
    static func needsYou(_ needs: Herder.NeedsYou) -> (symbol: String, red: Bool, text: String, action: String) {
        switch needs {
        case .question(let question):
            let asked = question.map(oneLine) ?? ""
            return ("questionmark.bubble", false, asked.isEmpty ? "Asks you a question" : "Asks: \(asked)", "Answer")
        case .needsPerson(let criterion, _):
            return ("person.crop.circle", false, "Needs your call: \(oneLine(criterion))", "Review")
        case .checksFailed(let failures, let criterion, let evidence):
            var text = "Checks failed \(times(failures))"
            if let why = evidence ?? criterion { text += " · \(oneLine(why))" }
            return ("xmark.octagon", true, text, "Review")
        case .readyToMerge(let checks, _):
            return ("arrow.triangle.merge", false, "Checks passed \(checks.passed) of \(checks.total) · ready to merge", "Merge")
        case .stalled:
            return ("pause.circle", false, "Stalled: the agent stopped coming back to it", "Review")
        }
    }

    /// "twice", "3 times".
    static func times(_ count: UInt32) -> String {
        switch count {
        case 1: "once"
        case 2: "twice"
        default: "\(count) times"
        }
    }

    /// "3 of 4 passed".
    static func passed(_ checks: CheckCount) -> String {
        "\(checks.passed) of \(checks.total) passed"
    }

    /// What a card says under its title: its project and area, without what its lane says.
    static func place(project: String?, area: String?, lanes: BoardLanes, oneProject: Bool) -> String {
        var parts: [String] = []
        if let project, lanes != .byProject, !oneProject { parts.append(project) }
        if let area, lanes != .byArea { parts.append(area) }
        return parts.joined(separator: " · ")
    }

    /// "New from Basecamp", "New from Jira · WEB-12".
    static func new(_ item: TaskRef) -> String {
        item.tracker == .jira ? "New from Jira · \(item.taskId)" : "New from \(item.tracker.name)"
    }

    /// What a native task waits on, in plain words.
    static func waitsOn(_ wait: LedgerWait) -> String {
        switch wait {
        case .session: "Waits on a session"
        case .question: "Waits on your answer"
        case .pr: "Waits on a pull request"
        case .text(let text): "Waits on \(oneLine(text))"
        case .unknown: "Waits on something"
        }
    }

    /// A pull request's state, as a card's foot says it.
    static func pr(_ state: PrState?) -> String {
        switch state {
        case .open: "PR open"
        case .draft: "Draft PR"
        case .merged: "Merged"
        case .closed: "PR closed"
        case nil: "PR"
        }
    }

    /// The stage stepper's steps.
    static let steps = ["To do", "Working", "Checking", "Done"]

    /// Where a stage is in the stepper.
    static func step(_ stage: Herder.TaskStage?) -> Int {
        switch stage {
        case .toDo, nil: 0
        case .working: 1
        case .checking: 2
        case .done: 4
        }
    }

    /// A criterion's glyph and tone.
    static func criterion(_ state: LedgerCriterionState) -> (symbol: String, tone: Tone, word: String) {
        switch state {
        case .passed: ("checkmark.circle.fill", .success, "Passed")
        case .failed: ("xmark.circle.fill", .danger, "Failed")
        case .needsPerson: ("person.crop.circle", .neutral, "Needs you")
        case .pending: ("circle", .neutral, "Not checked yet")
        }
    }

    /// A piece of evidence: what it says, what kind it is, and the page it opens, if any. Nil
    /// for a kind newer than this build.
    static func evidence(_ evidence: LedgerEvidence) -> (text: String, kind: String, url: String?)? {
        switch evidence {
        case .pr(let url): (url, "Pull request", url)
        case .deploy(let url): (url, "Deploy", url)
        case .answer(let text): (text, "Answer", nil)
        case .other(let text): (text, "Evidence", nil)
        case .unknown: nil
        }
    }

    /// Why a write-back to a tracker did not happen; nil for one that did or waits.
    static func writeBackFailure(_ writeBack: LedgerWriteBack) -> String? {
        guard case .failed(let reason) = writeBack.state else { return nil }
        return "Couldn’t update \(writeBack.task.tracker.name) \(writeBack.task.taskId). \(TaskWords.sentence(reason))"
    }

    /// `text` on one line.
    static func oneLine(_ text: String) -> String {
        text.split(whereSeparator: \.isNewline).joined(separator: " ").trimmingCharacters(in: .whitespaces)
    }
}
