#if os(macOS)
import AppKit
#endif
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Made-up pending asks (docs/specs/asks.md), as a hub lists them.
enum AskFixtures {
    static func approval(_ id: String, session: SessionId = "s-deploy", host: HostId = "devbox",
                         project: ProjectId = TaskFixtures.web, title: String? = "Ship the pricing page",
                         entry: LedgerEntryId? = nil, summary: String = "Bash: npm run deploy -- --prod",
                         secret: SecretStoreRequest? = nil, asked: Date = .now) -> PendingAsk {
        PendingAsk(hostId: host, sessionId: session, parent: nil, projectId: project, title: title, entryId: entry,
                   request: .approval(approvalId: id, summary: summary, secret: secret, secretRequest: nil),
                   reason: nil, askedAt: asked.ISO8601Format())
    }

    static func question(_ id: String, session: SessionId = "s-copy", host: HostId = "devbox",
                         project: ProjectId = TaskFixtures.web, title: String? = "Write the onboarding email",
                         entry: LedgerEntryId? = nil, text: String = "Which tone should the email take?\n\nMore detail.",
                         choices: [String] = ["Friendly", "Formal"], multiSelect: Bool = false,
                         asked: Date = .now) -> PendingAsk {
        PendingAsk(hostId: host, sessionId: session, parent: nil, projectId: project, title: title, entryId: entry,
                   request: .question(questionId: id, text: text, choices: choices, multiSelect: multiSelect),
                   reason: nil, askedAt: asked.ISO8601Format())
    }

    /// A hub the person owns, connected, listing `asks`, which keeps `covers` too.
    static func hub(_ asks: [PendingAsk], id: HostId = "h-hub", connection: ConnectionState = .connected,
                    sessions: [SessionId] = [], covers: [HostId] = ["devbox"]) -> Machine {
        var hub = machine(id, name: "studio", sessions: sessions, connection: connection)
        hub.hosts = ([id] + covers).map { FleetHost(hostId: $0, hostName: $0, online: true, lastSeen: "") }
        hub.pendingAsks = asks
        return hub
    }
}

struct AsksTests {
    private func titles(_ cards: [BoardCard]) -> [String] { cards.map(\.title) }

    @Test func anAskGoesOnItsTasksCardElseOnACardOfItsOwnAboveTheRest() {
        let earlier = Date.now.addingTimeInterval(-600)
        let asks = [
            HubAsk(hub: "h-hub", ask: AskFixtures.approval("a1", entry: "e-open", asked: earlier)),
            HubAsk(hub: "h-hub", ask: AskFixtures.question("q1")),
            // A dropped task doesn't show: its ask does, on a card of its own.
            HubAsk(hub: "h-hub", ask: AskFixtures.approval("a2", session: "s-font", title: "Try another font", entry: "e-dropped")),
        ]
        let cards = TaskBoard.cards(entries: TaskFixtures.entries().map { HubEntry(hub: "h-hub", entry: $0) },
                                    items: TaskFixtures.on(TaskFixtures.items()),
                                    areas: [AreaKey(hub: "h-hub", projectId: TaskFixtures.web): TaskFixtures.areas],
                                    asks: asks) { _ in nil }
        let board = TaskBoard(cards, projectId: nil, areaId: nil, query: "")
        let needsYou = board.column(.needsYou)
        // The asks first, the newest first; then the ledger's own.
        #expect(titles(Array(needsYou.prefix(3))) == ["Write the onboarding email", "Try another font",
                                                      "Write the onboarding email copy"])
        #expect(needsYou.prefix(3).allSatisfy { $0.ask != nil })
        #expect(needsYou.dropFirst(3).allSatisfy { $0.ask == nil })
        // The task that asks moved from To do to Needs you, once.
        let task = needsYou.first { $0.entry?.entry.entryId == "e-open" }
        #expect(task?.ask?.requestId == "a1")
        #expect(!board.column(.toDo).contains { $0.entry?.entry.entryId == "e-open" })
        // A session's own card is in its project, and opens no task page.
        let own = needsYou[0]
        #expect(own.projectId == TaskFixtures.web)
        #expect(!own.opensPage)
        #expect(TaskBoard.status(board.counts()) == "6 need you · 4 working · 1 checking")
        // In lanes by area, the sessions' own asks lead, in a lane of their own.
        let lanes = board.lanes(.byArea, areas: TaskFixtures.areas, projectName: { $0 })
        #expect(lanes.first?.title == "Sessions")
        #expect(Set(titles(lanes.first?.cards[.needsYou] ?? [])) == ["Write the onboarding email", "Try another font"])
        // Search finds an ask by what it asks.
        #expect(titles(TaskBoard(cards, projectId: nil, areaId: nil, query: "which tone").cards) == ["Write the onboarding email"])
    }

    @Test func anAskSaysOneLineAndHowItIsAnswered() {
        let approval = HubAsk(hub: "h", ask: AskFixtures.approval("a"))
        #expect(approval.line == "Bash: npm run deploy -- --prod")
        #expect(approval.answer == .allowDeny)
        guard case .approval(let id, .deny) = approval.body(allow: false) else {
            Issue.record("not an approval's answer")
            return
        }
        #expect(id == "a")
        let question = HubAsk(hub: "h", ask: AskFixtures.question("q"))
        #expect(question.line == "Which tone should the email take?")
        #expect(question.answer == .choices(["Friendly", "Formal"]))
        #expect(HubAsk(hub: "h", ask: AskFixtures.question("q", choices: [])).answer == .reply)
        #expect(HubAsk(hub: "h", ask: AskFixtures.question("q", multiSelect: true)).answer == .open)
        #expect(HubAsk(hub: "h", ask: AskFixtures.question("q", choices: ["A", "B", "C", "D", "E"])).answer == .open)
        let secret = SecretStoreRequest(path: "/tmp/key", bytes: 32, fingerprint: "", set: "deploy", name: "STRIPE_KEY", description: "", deleteFileAfter: false)
        let store = HubAsk(hub: "h", ask: AskFixtures.approval("s", secret: secret))
        #expect(store.answer == .open)
        #expect(store.line == "Store the secret STRIPE_KEY")
        #expect(HubAsk(hub: "h", ask: AskFixtures.approval("a", title: nil)).title == "Untitled session")
    }

    @Test func theAsksAreTheConnectedHubsEachOnceTheOldestFirst() {
        let old = AskFixtures.approval("a", asked: .now.addingTimeInterval(-60))
        let new = AskFixtures.question("q")
        let asks = Fleet.asks([
            AskFixtures.hub([new, old]),
            AskFixtures.hub([old], id: "h-two"),
            AskFixtures.hub([AskFixtures.question("gone")], id: "h-off", connection: .disconnected(error: "gone")),
            machine("devbox", name: "devbox", sessions: []),
        ])
        #expect(asks.map(\.requestId) == ["a", "q"])
    }

    @Test func withAHubConnectedOnlyASessionWithAnAskOnItsListWaits() {
        var asking = Script("01A", host: "devbox")
        var held = Script("01B", host: "devbox")
        let sessions = [
            asking.key: asking.model([
                created(), .approvalRequested(approvalId: "a", turnId: "t", toolCallId: "i", summary: "deploy",
                                              routedTo: .user, reason: nil, secret: nil, secretRequest: nil),
            ]),
            held.key: held.model([
                created(), .approvalRequested(approvalId: "b", turnId: "t", toolCallId: "i", summary: "rm -rf",
                                              routedTo: .user, reason: nil, secret: nil, secretRequest: nil),
            ]),
        ]
        let host = machine("devbox", name: "devbox", sessions: ["01A", "01B"])
        // No hub: every request waits, as before.
        #expect(Set(Lists(machines: [host], sessions: sessions).requests.map(\.requestId)) == ["a", "b"])
        // The hub lists only 01A's: 01B's is held for the agent.
        let hub = AskFixtures.hub([AskFixtures.approval("a", session: "01A")])
        let lists = Lists(machines: [host, hub], sessions: sessions)
        #expect(lists.requests.map(\.requestId) == ["a"])
        #expect(lists.waiting == [asking.key])
        // The hub offline: back to every request.
        let offline = AskFixtures.hub([], connection: .disconnected(error: "gone"))
        #expect(Lists(machines: [host, offline], sessions: sessions).requests.count == 2)
        // A machine the hub doesn't keep: its sessions wait as before.
        let elsewhere = AskFixtures.hub([AskFixtures.approval("a", session: "01A")], covers: [])
        #expect(Lists(machines: [host, elsewhere], sessions: sessions).requests.count == 2)
    }

    @Test func whileTheHubIsAwayNothingIsNewsAndNothingIsWithdrawn() {
        let now = Date.now
        let ask = HubAsk(hub: "h-hub", ask: AskFixtures.question("q", session: "01A"))
        var alerts = RequestAlerts()
        #expect(alerts.update([], asks: [ask], now: now).asks.count == 1)
        // The hub drops: its ask stays known, and a request held for the agent shows up locally.
        var held = Script("01B", host: "devbox")
        let model = held.model([
            created(), .approvalRequested(approvalId: "b", turnId: "t", toolCallId: "i", summary: "rm -rf",
                                          routedTo: .user, reason: nil, secret: nil, secretRequest: nil),
        ])
        let lists = Lists(machines: [machine("devbox", name: "devbox", sessions: ["01B"])], sessions: [held.key: model])
        let away = alerts.update(lists.requests, away: true, now: now)
        #expect(away.post.isEmpty && away.asks.isEmpty && away.withdraw.isEmpty)
        // Back, with the same list: nothing notifies again.
        let back = alerts.update([], asks: [ask], now: now)
        #expect(back.post.isEmpty && back.asks.isEmpty)
    }

    @Test func anAskThatJoinsTheListNotifiesOnceAndNotAgainForItsRequest() {
        let now = Date.now
        let ask = HubAsk(hub: "h-hub", ask: AskFixtures.question("q", session: "01A", asked: now.addingTimeInterval(-11 * 60)))
        var alerts = RequestAlerts()
        // Held for the agent: not on the list, no notification.
        #expect(alerts.update([], asks: [], now: now).asks.isEmpty)
        // The agent let it time out: it joins the list, 11 minutes after it was asked.
        let joined = alerts.update([], asks: [ask], now: now)
        #expect(joined.asks.map(\.id) == [ask.id])
        #expect(alerts.count == 1)
        #expect(alerts.update([], asks: [ask], now: now).asks.isEmpty)
        // Answered elsewhere: its notification goes.
        #expect(alerts.update([], asks: [], now: now).withdraw == [RequestAlerts.identifier(ask)])
    }

    @Test func aRequestNotifiedAlreadyIsNotNotifiedAgainAsAnAsk() throws {
        var script = Script("01A", host: "devbox")
        let model = script.model([
            created(), .questionAsked(questionId: "q", turnId: "t", text: "Which?", choices: ["A", "B"], multiSelect: false,
                                      routedTo: .user, reason: nil),
        ])
        let lists = Lists(machines: [machine("devbox", name: "devbox", sessions: ["01A"])], sessions: [script.key: model])
        let request = try #require(lists.requests.first)
        let ask = HubAsk(hub: "h-hub", ask: AskFixtures.question("q", session: "01A", asked: request.since))
        var alerts = RequestAlerts()
        let first = alerts.update([request], asks: [ask], now: request.since.addingTimeInterval(5))
        #expect(first.post.map(\.requestId) == ["q"])
        #expect(first.asks.isEmpty)
        #expect(alerts.count == 1)
    }

    @Test func anAsksNotificationNamesTheSessionAndWhatItAsks() {
        let said = RequestAlerts.content(of: HubAsk(hub: "h", ask: AskFixtures.approval("a")), place: "web")
        #expect(said.title == "Ship the pricing page needs your approval")
        #expect(said.subtitle == "web")
        #expect(said.body == "Bash: npm run deploy -- --prod")
    }

    @Test func aProjectListsItsOwnSessionsAsksTheNewestFirst() {
        let asks = Fleet.asks([AskFixtures.hub([
            AskFixtures.approval("a", asked: .now.addingTimeInterval(-60)),
            AskFixtures.question("q"),
            AskFixtures.question("other", project: TaskFixtures.api),
        ])])
        #expect(ProjectSessions.asks(asks, projectId: TaskFixtures.web, query: "").map(\.requestId) == ["q", "a"])
        #expect(ProjectSessions.asks(asks, projectId: TaskFixtures.web, query: "deploy").map(\.requestId) == ["a"])
        #expect(ProjectSessions.asks(asks, projectId: nil, query: "").isEmpty)
    }

    @Test func aSessionWithAnAsksRowLeavesTheTasksBelow() {
        let lists = Lists(machines: [machine("devbox", name: "devbox", sessions: ["01A", "01B"])], sessions: [:])
        let live = lists.projects.flatMap(\.live)
        #expect(live.count == 2)
        let asked = SessionKey(hostId: "devbox", sessionId: "01A")
        #expect(ProjectSessions.open(live, query: "", asked: [asked]).map(\.lead.key.sessionId) == ["01B"])
        #expect(ProjectSessions.open(live, query: "", asked: []).count == 2)
    }

    @MainActor @Test func theAgentsLineNamesTheOldestAskWhileItHasNoneOfItsOwn() throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        var hub = machine("box", name: "box", sessions: ["01A"], personId: "p1")
        hub.sessions[0].chat = true
        hub.sessions[0].personalAgent = "p1"
        hub.hosts = [FleetHost(hostId: "box", hostName: "box", online: true, lastSeen: "")]
        fleet.setMachinesForTesting([hub])
        #expect(AgentLine.now(fleet)?.ask == nil)
        hub.pendingAsks = [AskFixtures.question("new"), AskFixtures.approval("old", asked: .now.addingTimeInterval(-60))]
        fleet.setMachinesForTesting([hub])
        let line = try #require(AgentLine.now(fleet))
        #expect(line.ask?.requestId == "old")
        #expect(line.act == .ask)
    }

    @Test func theAgentsLineNamesAnAskWithWhatItAsks() {
        let line = AgentLine.asking(HubAsk(hub: "h", ask: AskFixtures.question("q")))
        #expect(line.text == "Write the onboarding email: Which tone should the email take?")
        #expect(line.act == .ask)
        #expect(line.tone == .news)
    }
}

#if os(macOS)
/// What is typed to an ask and not sent, in the field the surfaces show.
///
/// Each wait ends with the change it is for, however long a busy Mac takes; the limit only ends
/// a test whose change never comes.
@Suite(.timeLimit(.minutes(10))) @MainActor struct AskReplyTests {
    /// A client whose hub takes every answer, or refuses it; with `holds`, once released.
    private final class AnsweringClient: Client, @unchecked Sendable {
        var takes = false
        var holds = false
        @MainActor private var waiting: [CheckedContinuation<Void, Never>] = []
        /// How many answers are under way.
        @MainActor var held: Int { waiting.count }

        @MainActor func release() {
            for answer in waiting { answer.resume() }
            waiting = []
        }

        @MainActor private func hold() async {
            await withCheckedContinuation { waiting.append($0) }
        }

        override func answerAsk(hub: HostId, hostId: HostId, sessionId: SessionId, answer: SessionAnswerBody) async throws {
            if holds { await hold() }
            if !takes { throw CancellationError() }
        }
    }

    /// The oldest ask's answer, in one view reused as that ask changes.
    private struct Oldest: View {
        let fleet: Fleet
        let drawing: Drawing
        var body: some View {
            if let ask = fleet.pendingAsks.first { AskAnswers(fleet: fleet, ask: ask) }
            Drawn(drawing: drawing, count: drawing.asked)
        }
    }

    /// The drawings asked for, and the last one done.
    @MainActor @Observable final class Drawing {
        var asked = 0
        @ObservationIgnored var done = 0
    }

    /// Says which drawing it is part of.
    private struct Drawn: NSViewRepresentable {
        let drawing: Drawing
        let count: Int
        func makeNSView(context: Context) -> NSView { NSView() }
        func updateNSView(_ view: NSView, context: Context) { drawing.done = count }
    }

    /// The oldest ask's answer in a window, its field typed in and sent from as a person does.
    @MainActor private final class Shown {
        let client: AnsweringClient
        let fleet: Fleet
        private let drawing = Drawing()
        private let profile = temporaryProfile()
        private let host: NSHostingView<Oldest>
        private let window: NSWindow

        init() throws {
            let opened = try Client.open(configDir: profile.path, client: "test")
            client = AnsweringClient(unsafeFromHandle: opened.uniffiCloneHandle())
            fleet = Fleet(client: client)
            host = NSHostingView(rootView: Oldest(fleet: fleet, drawing: drawing))
            window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 120),
                              styleMask: [.titled], backing: .buffered, defer: false)
            window.contentView = host
            window.makeKeyAndOrderFront(nil)
        }

        func close() {
            window.orderOut(nil)
            window.contentView = nil
            try? FileManager.default.removeItem(at: profile)
        }

        func field(in view: NSView? = nil) -> NSTextField? {
            let view = view ?? host
            if let field = view as? NSTextField, field.isEditable { return field }
            return view.subviews.lazy.compactMap { self.field(in: $0) }.first
        }

        /// Waits for `condition`; false once the test's time limit ends it.
        func comes(_ condition: () -> Bool) async -> Bool {
            while !condition() {
                do { try await Task.sleep(for: .milliseconds(50)) } catch { return false }
            }
            return true
        }

        func shows(_ text: String) async -> Bool { await comes { self.field()?.stringValue == text } }

        /// Whether the field comes to take typing, or stops taking it.
        func becomes(enabled: Bool) async -> Bool { await comes { self.field()?.isEnabled == enabled } }

        /// Whether the field takes typing, once all that changed before is drawn.
        func enabledOnceDrawn() async -> Bool? {
            drawing.asked += 1
            #expect(await comes { self.drawing.done == self.drawing.asked })
            return field()?.isEnabled
        }

        func type(_ text: String) throws {
            let field = try #require(self.field())
            window.makeFirstResponder(field)
            try #require(field.currentEditor() as? NSTextView).insertText(text, replacementRange: NSRange(location: 0, length: 0))
        }

        /// Return, in the field.
        func submit() throws {
            window.makeFirstResponder(self.field())
            try #require(self.field()?.currentEditor() as? NSTextView).insertNewline(nil)
        }

        /// Waits until the answer to `ask` is taken. The fleet forgets its reply and the view
        /// handles the answer in one go, so both are done then.
        func took(_ ask: PendingAsk) async -> Bool {
            let asking = HubAsk(hub: "h-hub", ask: ask).asking
            return await comes { self.fleet.askReplies[asking] == nil }
        }

        func list(_ asks: PendingAsk...) { fleet.setMachinesForTesting([AskFixtures.hub(asks)]) }

        /// The hub goes away, and its asks with it.
        func drop() async {
            fleet.setMachinesForTesting([AskFixtures.hub([], connection: .disconnected(error: "gone"))])
            #expect(await comes { self.field() == nil })
        }
    }

    @Test func aTypedReplyOutlastsItsHubsAbsenceUntilItIsTaken() async throws {
        let view = try Shown()
        defer { view.close() }
        let fleet = view.fleet
        let one = AskFixtures.question("q1", choices: [])
        let two = AskFixtures.question("q2", choices: [])
        // A provider's question ids start over with each of its processes: another question.
        let again = AskFixtures.question("q1", choices: [], asked: .now.addingTimeInterval(60))

        view.list(one)
        #expect(await view.shows(""))
        try view.type("Ship it")
        await view.drop()
        view.list(one)
        #expect(await view.shows("Ship it"))

        // The view reused for another ask shows that ask's own.
        view.list(two)
        #expect(await view.shows(""))
        try view.type("Wait")
        view.list(one)
        #expect(await view.shows("Ship it"))
        view.list(two)
        #expect(await view.shows("Wait"))
        view.list(one)
        #expect(await view.shows("Ship it"))
        view.list(again)
        #expect(await view.shows(""))

        // Refused: kept.
        let asked = HubAsk(hub: "h-hub", ask: one)
        await #expect(throws: CancellationError.self) { try await fleet.answerAsk(asked, asked.body(.text(text: "Ship it"))) }
        await view.drop()
        view.list(one)
        #expect(await view.shows("Ship it"))

        // Sent from the field and taken: gone, and the other ask's stays.
        view.client.takes = true
        try view.submit()
        #expect(await view.comes { fleet.askReplies[asked.asking] == nil })
        #expect(await view.becomes(enabled: false))
        view.list(again)
        #expect(await view.becomes(enabled: true))
        #expect(await view.shows(""))
        await view.drop()
        view.list(one)
        #expect(await view.shows(""))
        view.list(two)
        #expect(await view.shows("Wait"))
    }

    /// `other` is another session's ask, or a later one with the same id: a provider's ids repeat.
    @Test(arguments: ["q2", "q1"])
    func aLateAnswerLeavesTheAskShownMeanwhileAlone(other: String) async throws {
        let view = try Shown()
        defer { view.close() }
        view.client.takes = true
        view.client.holds = true
        let one = AskFixtures.question("q1", choices: [])
        let two = AskFixtures.question(other, choices: [], asked: .now.addingTimeInterval(60))

        view.list(one)
        #expect(await view.shows(""))
        try view.type("Ship it")
        try view.submit()
        #expect(await view.comes { view.client.held == 1 })
        #expect(await view.becomes(enabled: false))

        // The view moves on, and the answer to the ask it showed before is taken.
        view.list(two)
        #expect(await view.becomes(enabled: true))
        view.client.release()
        #expect(await view.took(one))
        #expect(await view.enabledOnceDrawn() == true)
    }

    @Test func anAskShownAgainStillWaitsForItsAnswer() async throws {
        let view = try Shown()
        defer { view.close() }
        view.client.takes = true
        view.client.holds = true
        let one = AskFixtures.question("q1", choices: [])
        let two = AskFixtures.question("q2", choices: [])

        view.list(one)
        #expect(await view.shows(""))
        try view.type("Ship it")
        try view.submit()
        #expect(await view.comes { view.client.held == 1 })
        view.list(two)
        #expect(await view.becomes(enabled: true))
        // Back while its answer is under way: not to be answered twice.
        view.list(one)
        #expect(await view.shows("Ship it"))
        #expect(await view.enabledOnceDrawn() == false)
        // Taken: it stays so.
        view.client.release()
        #expect(await view.took(one))
        #expect(await view.enabledOnceDrawn() == false)
    }
}
#endif
