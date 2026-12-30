import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing
#if os(macOS)
import AppKit
#endif

/// Ada's agent Juniper on `studio`, its helper and two sessions of hers, all made up.
@MainActor enum AgentSample {
    typealias Chat = AgentScript
    static let agent = SessionKey(hostId: "studio", sessionId: id("AA"))
    static let helper = SessionKey(hostId: "studio", sessionId: id("AB"))
    static let task = SessionKey(hostId: "studio", sessionId: id("AC"))
    static let other = SessionKey(hostId: "studio", sessionId: id("AD"))

    /// The id of a session made now, as the lists group sessions by the day their ids say.
    static func id(_ suffix: String) -> SessionId {
        let digits = Array("0123456789ABCDEFGHJKMNPQRSTVWXYZ")
        var time = UInt64(Date.now.timeIntervalSince1970 * 1000), stamp = ""
        for _ in 0..<10 { (stamp, time) = (String(digits[Int(time % 32)]) + stamp, time / 32) }
        return stamp + String(repeating: "0", count: 14) + suffix
    }

    static func empty() throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        return fleet
    }

    static func machine(status: SessionStatus = .idle) -> Machine {
        var studio = HerderKitTests.machine("studio", name: "studio", sessions: [agent, helper, task, other].map(\.sessionId),
                                            hosts: [FleetHost(hostId: "studio", hostName: "studio", online: true, lastSeen: "")],
                                            personId: "p1")
        studio.sessions[0].chat = true
        studio.sessions[0].personalAgent = "p1"
        studio.sessions[0].title = "Juniper"
        studio.sessions[0].status = status
        studio.sessions[1].parent = agent.sessionId
        for (index, title) in [(1, "Fix the sign-in button"), (2, "Add a dark theme"), (3, "Speed up the search page")] {
            studio.sessions[index].title = title
            studio.sessions[index].projectId = "github.com/acme/app"
        }
        return studio
    }

    /// The fleet once the agent's session has done `bodies`, its helper `helperBodies`, and
    /// `other`, a helper too then, `second`.
    static func fleet(_ bodies: [EventBody] = [], helper helperBodies: [EventBody] = [], second: [EventBody] = []) throws -> Fleet {
        let fleet = try empty()
        var studio = machine()
        if !second.isEmpty { studio.sessions[3].parent = agent.sessionId }
        fleet.setMachinesForTesting([studio])
        fleet.personalAgent = PersonalAgent(enabled: true, name: "Juniper", named: true, defaultName: "Collie", prompt: "")
        apply([Chat.created] + bodies, to: agent, in: fleet)
        if !helperBodies.isEmpty {
            apply([created(task: "Fix the sign-in button", parent: agent.sessionId)] + helperBodies, to: helper, in: fleet)
        }
        if !second.isEmpty {
            apply([created(task: "Speed up the search page", parent: agent.sessionId)] + second, to: other, in: fleet)
        }
        for (key, title) in [(task, "Add a dark theme"), (other, "Speed up the search page")] where key == task || second.isEmpty {
            apply([created(), .titleChanged(title: title, source: .auto),
                   .itemAdded(item: Chat.item("c1", "a", .assistantMessage(text: "The first version is ready to try."))),
                   .sessionStatusChanged(status: .idle, retryAt: nil)], to: key, in: fleet)
        }
        // As a hub lists them, what waits for the person (docs/specs/asks.md).
        studio.pendingAsks = [agent, helper, task, other].flatMap { key in asks(of: key, in: fleet) }
        // Rebuilds the lists at once.
        fleet.setMachinesForTesting([studio])
        return fleet
    }

    /// `key`'s requests that went to the person, as its hub's pending asks.
    static func asks(of key: SessionKey, in fleet: Fleet) -> [PendingAsk] {
        let model = fleet.session(key)
        return ((model?.approvals ?? []) + (model?.questions ?? [])).filter { $0.routedTo == .user }.map { pending in
            let request: AskRequest = switch pending.kind {
            case .approval(let summary): .approval(approvalId: pending.id, summary: summary, secret: nil, secretRequest: nil)
            case .question(let text, let choices, let multiSelect):
                .question(questionId: pending.id, text: text, choices: choices, multiSelect: multiSelect)
            }
            return PendingAsk(hostId: key.hostId, sessionId: key.sessionId, parent: nil, projectId: "", title: nil,
                              entryId: nil, request: request, reason: nil, askedAt: pending.since.ISO8601Format())
        }
    }

    static func apply(_ bodies: [EventBody], to key: SessionKey, in fleet: Fleet) {
        var script = Script(key.sessionId, host: key.hostId)
        fleet.applyForTesting(SessionUpdate(events: bodies.enumerated().map { index, body in
            var event = script.event(body)
            event.at = Date.now.addingTimeInterval(Double(index - bodies.count) * 3).ISO8601Format()
            return event
        }, streaming: []), to: key)
    }

    static func question(_ text: String = "Publish the release notes now?", _ choices: [String] = ["Publish", "Wait"],
                         id: String = "q", multiSelect: Bool = false) -> EventBody {
        .questionAsked(questionId: id, turnId: "t1", text: text, choices: choices, multiSelect: multiSelect,
                       routedTo: .user, reason: nil)
    }

    static let approval = EventBody.approvalRequested(
        approvalId: "p", turnId: "t1", toolCallId: "c", summary: "Run gh release create v2.4", routedTo: .user, reason: nil,
        secret: nil, secretRequest: nil)

    /// A turn for Ada that waits on `requests`.
    static func waits(_ requests: [EventBody]) -> [EventBody] {
        Chat.turn("t1", [Chat.asks("t1", "Get the release out.")],
                  Chat.runs("t1") + requests + [.sessionStatusChanged(status: .needsYou, retryAt: nil)], ends: false)
    }

    static let answered = Chat.turn("t1", [Chat.asks("t1", "Where does the sign-in fix stand?")],
                                    Chat.runs("t1") + [Chat.says("t1", "It is merged.\n\nThe button works on every screen now.")])
}

@MainActor struct AgentLineTests {
    private typealias Chat = AgentScript

    @Test func thereIsNoLineWithoutAnAgentOrAHubThatRunsThem() throws {
        let fleet = try AgentSample.empty()
        #expect(AgentLine.now(fleet) == nil)
        fleet.personalAgent = PersonalAgent(name: "Collie", named: false, defaultName: "Collie", prompt: "")
        #expect(AgentLine.now(fleet) == nil)
        #expect(CommandRoute(.agentChat, fleet: fleet, item: .board)
            == .problem("Your agent needs a hub with the Personal agent on"))
        // On, but none runs: why, as the hub says it.
        fleet.personalAgent?.enabled = true
        #expect(AgentLine.now(fleet) == AgentLine(text: "Starting…"))
        fleet.personalAgent?.waiting = "no online machine runs hub work"
        #expect(AgentLine.now(fleet) == AgentLine(text: "Waiting: no online machine runs hub work", tone: .attention))
        #expect(CommandRoute(.agentChat, fleet: fleet, item: .board) == .agentChat(toggles: true))
        #expect(CommandRoute(.openAgentChat, fleet: fleet, item: .board) == .agentChat(toggles: false))
        // Off, but one still listed: its requests stay in reach.
        fleet.setMachinesForTesting([AgentSample.machine()])
        fleet.personalAgent = PersonalAgent(name: "Collie", named: false, defaultName: "Collie", prompt: "")
        #expect(AgentLine.now(fleet) != nil)
    }

    @Test func atRestTheLineSaysWhatTheAgentFollows() throws {
        let fleet = try AgentSample.fleet()
        #expect(AgentLine.now(fleet) == AgentLine(text: "Ready"))
        fleet.agentFollows = 1
        #expect(AgentLine.now(fleet)?.text == "Following 1 session")
        fleet.agentFollows = 5
        #expect(AgentLine.now(fleet) == AgentLine(text: "Following 5 sessions"))
    }

    /// Sessions of unfinished tasks, each once, whichever machine has it.
    @Test func whatItFollowsIsItsUnfinishedTasksSessions() {
        func entry(_ id: String, _ status: LedgerStatus, _ sessions: [LedgerSession]) -> LedgerEntry {
            LedgerEntry(entryId: id, spec: LedgerEntrySpec(goal: id, sessions: sessions, status: status, decisions: [], prs: [],
                                                           openQuestions: [], kind: .work), createdAt: "", updatedAt: "")
        }
        let one = LedgerSession(sessionId: "1", hostId: "a"), elsewhere = LedgerSession(sessionId: "1", hostId: "b")
        let two = LedgerSession(sessionId: "2", hostId: "a"), three = LedgerSession(sessionId: "3", hostId: "a")
        #expect(AgentLine.followed([]) == 0)
        // Finished work that a checker still checks is not done.
        #expect(AgentLine.followed([entry("c", .checking, [three])]) == 1)
        #expect(AgentLine.followed([entry("w", .active, [one, two]), entry("x", .blocked, [one]), entry("y", .open, [elsewhere]),
                                    entry("z", .done, [three]), entry("v", .dropped, [three]), entry("u", .open, [])]) == 3)
    }

    @Test func aTurnThePersonWaitsForSaysItWorks() throws {
        let working = try AgentSample.fleet(Chat.turn("t1", [Chat.asks("t1", "Go on.")], Chat.runs("t1"), ends: false))
        #expect(AgentLine.now(working) == AgentLine(text: "Working…"))
        // On a note of herder's it stays quiet.
        let quiet = try AgentSample.fleet(Chat.turn("t1", [Chat.note("t1")], Chat.runs("t1"), ends: false))
        #expect(AgentLine.now(quiet) == AgentLine(text: "Ready"))
        let limited = try AgentSample.fleet([.sessionStatusChanged(status: .waitingForCapacity, retryAt: nil)])
        #expect(AgentLine.now(limited) == AgentLine(text: "Waiting for capacity"))
        let signedOut = try AgentSample.fleet([.sessionStatusChanged(status: .needsLogin, retryAt: nil)])
        #expect(AgentLine.now(signedOut) == AgentLine(text: "Needs sign-in", tone: .attention, badge: .needsYou))
        let failed = try AgentSample.fleet([.sessionStatusChanged(status: .error, retryAt: nil)])
        #expect(AgentLine.now(failed) == AgentLine(text: "Error", tone: .failure, badge: .error))
    }

    /// Two short choices to one question are answered in the line; anything longer in the chat.
    @Test func onlyASimpleQuestionIsAnsweredInTheLine() throws {
        let publish = try AgentSample.fleet(AgentSample.waits([AgentSample.question()]))
        let simple = try #require(AgentLine.now(publish))
        #expect(simple.text == "Publish the release notes now?")
        #expect(simple.act == .choices(["Publish", "Wait"]))
        #expect(simple.tone == .attention && simple.badge == .needsYou)
        #expect(simple.request?.requestId == "q")
        for asked in [
            [AgentSample.question("Which day?", ["Today", "Tomorrow", "Friday"])], [AgentSample.question("Which day?", [])],
            [AgentSample.question("Which?", ["Publish", "Wait until Friday’s sync"])],
            [AgentSample.question("Which?", ["Web", "App"], multiSelect: true)],
            [AgentSample.question(), AgentSample.question("And the post?", id: "r")],
        ] {
            let fleet = try AgentSample.fleet(AgentSample.waits(asked))
            #expect(AgentLine.now(fleet)?.act == .answer, "\(asked)")
        }
    }

    /// An approval is never settled from the line: its button opens the chat, whose card shows
    /// what it allows. The agent's own request comes before a helper's.
    @Test func anApprovalIsOnlyReviewedFromTheLine() throws {
        let release = try AgentSample.fleet(AgentSample.waits([AgentSample.approval]))
        let own = try #require(AgentLine.now(release))
        #expect(own.text == "Needs your approval")
        #expect(own.act == .review)
        let helpers = try AgentSample.fleet(helper: AgentSample.waits([AgentSample.approval]))
        #expect(AgentLine.now(helpers)?.act == .review)
        #expect(AgentLine.now(helpers)?.request?.session.key == AgentSample.helper)
        // Of two helpers', the one that waits longest: its events since put it before the other's.
        let since = Array(repeating: EventBody.sessionStatusChanged(status: .needsYou, retryAt: nil), count: 3)
        let two = try AgentSample.fleet(helper: AgentSample.waits([AgentSample.approval]), second: AgentSample.waits([AgentSample.approval]) + since)
        #expect(two.lists.requests.count == 2)
        #expect(AgentLine.now(two)?.request?.session.key == AgentSample.other)
        let both = try AgentSample.fleet(AgentSample.waits([AgentSample.question()]), helper: AgentSample.waits([AgentSample.approval]))
        #expect(AgentLine.now(both)?.request?.session.key == AgentSample.agent)
    }

    /// An answer not seen on this device is the line's news, by its first line, until the chat
    /// showed it; the quiet turns after it leave it.
    @Test func anUnseenAnswerIsNews() async throws {
        let fleet = try AgentSample.fleet()
        fleet.isScrolling = { false }
        var script = Script(AgentSample.agent.sessionId, host: AgentSample.agent.hostId)
        _ = script.event(Chat.created)
        func receive(_ bodies: [EventBody]) async {
            for body in bodies {
                let update = SessionUpdate(events: [script.event(body)], streaming: [])
                #expect(await fleet.receive(update, for: AgentSample.agent))
            }
            fleet.setMachinesForTesting([AgentSample.machine()])
        }
        await receive([.sessionStatusChanged(status: .idle, retryAt: nil)])
        await receive(AgentSample.answered)
        #expect(AgentLine.now(fleet) == AgentLine(text: "It is merged.", tone: .news))
        await receive(Array(Chat.quiet("t2").prefix(5)))
        #expect(AgentLine.now(fleet)?.text == "It is merged.")
        fleet.watch(AgentSample.agent)
        fleet.unwatch(AgentSample.agent)
        #expect(AgentLine.now(fleet)?.text == "Ready")
    }

    /// A turn set aside for a newer message, or stopped, said nothing to read.
    @Test func aTurnThatWasStoppedIsNoNews() async throws {
        let fleet = try AgentSample.fleet()
        fleet.isScrolling = { false }
        var script = Script(AgentSample.agent.sessionId, host: AgentSample.agent.hostId)
        _ = script.event(Chat.created)
        for body in [EventBody.sessionStatusChanged(status: .idle, retryAt: nil)]
            + Chat.turn("t1", [Chat.asks("t1", "Where does it stand?")], Chat.runs("t1") + [Chat.says("t1", "Let me look.")], ends: false)
            + [.turnInterrupted(turnId: "t1"), .sessionStatusChanged(status: .idle, retryAt: nil)] {
            let update = SessionUpdate(events: [script.event(body)], streaming: [])
            #expect(await fleet.receive(update, for: AgentSample.agent))
        }
        fleet.setMachinesForTesting([AgentSample.machine()])
        #expect(AgentLine.now(fleet)?.text == "Ready")
    }

    /// The line has no Markdown marks.
    @Test func theLineIsPlainText() {
        #expect(AgentLine.plain("## **Merged** `fix/sign-in`\nMore") == "Merged fix/sign-in")
        #expect(AgentLine.plain("- [the PR](https://example.com) is ready") == "the PR is ready")
        #expect(AgentLine.plain("Publish 2 * 3 notes?") == "Publish 2 * 3 notes?")
    }

    /// The chat closing over the session it just opened in full leaves that one seen.
    @Test func anAnswerReadInFullIsNoNews() async throws {
        let fleet = try AgentSample.fleet()
        fleet.isScrolling = { false }
        var script = Script(AgentSample.agent.sessionId, host: AgentSample.agent.hostId)
        _ = script.event(Chat.created)
        let chat = UUID(), full = UUID()
        fleet.watch(AgentSample.agent, by: chat)
        fleet.watch(AgentSample.agent, by: full)
        fleet.unwatch(AgentSample.agent, by: chat)
        for body in [EventBody.sessionStatusChanged(status: .idle, retryAt: nil)] + AgentSample.answered {
            let update = SessionUpdate(events: [script.event(body)], streaming: [])
            #expect(await fleet.receive(update, for: AgentSample.agent))
        }
        fleet.setMachinesForTesting([AgentSample.machine()])
        #expect(AgentLine.now(fleet)?.text == "Ready")
    }

    /// A message names the page on screen; a command goes as it is typed.
    @Test func aMessageNamesThePageOnScreen() {
        #expect(AgentPage.adding("Add a dark theme", to: "How is this going?")
            == "How is this going?\n\n(On screen in herder: Add a dark theme)")
        #expect(AgentPage.adding(nil, to: "How is this going?") == "How is this going?")
        #expect(AgentPage.adding("Skills", to: "/compact") == "/compact")
        #expect(AgentPage.adding("Skills", to: "") == "(On screen in herder: Skills)")
    }

    /// No message names a page unless the person adds it; the attach menu offers the one behind the
    /// chat, by a name that fits.
    @Test func aPageIsNamedOnlyOnceItIsAdded() {
        #expect(AgentPage(behind: "Skills").added == nil)
        #expect(AgentPage(behind: "Skills").offered == "Skills")
        #expect(AgentPage(behind: "Skills", added: "Skills").offered == nil)
        #expect(AgentPage(behind: "Hub", added: "Skills").offered == "Hub")
        #expect(AgentPage(behind: nil).offered == nil)
        #expect(AgentPage.title("Skills") == "This page: Skills")
        #expect(AgentPage.title("Compare the battery replacement and bracelet links") == "This page: Compare the battery replacement and bra…")
    }

    /// The chat opens at the window's bottom right, stays where it is moved to, and is whole in a
    /// window that got smaller, without forgetting where it was.
    @Test func theChatStaysWhereItIsMoved() {
        let window = CGSize(width: 1240, height: 724)
        #expect(AgentPlace.size(in: window) == AgentPanel.size)
        #expect(AgentPlace().shown(in: window) == AgentPlace())
        let moved = AgentPlace().shown(in: window, moved: CGSize(width: -300, height: -50))
        #expect(moved == AgentPlace(right: 300, bottom: 50))
        // No further than the window's edges.
        #expect(moved.shown(in: window, moved: CGSize(width: 900, height: 900)) == AgentPlace())
        #expect(moved.shown(in: window, moved: CGSize(width: -2000, height: -2000)) == AgentPlace(right: 860, bottom: 92))
        let small = CGSize(width: 500, height: 400)
        #expect(AgentPlace.size(in: small) == CGSize(width: 356, height: 348))
        #expect(moved.shown(in: small) == AgentPlace(right: 120, bottom: 0))
        #expect(moved.shown(in: window) == moved)
    }

    /// The page on top, else the open session, else the section; the lists of everything and the
    /// agent's own session name nothing.
    @Test func thePageOnScreenHasOneName() throws {
        let fleet = try AgentSample.fleet()
        func name(_ page: Page? = nil, _ session: SessionKey? = nil, _ item: SidebarItem = .board) -> String? {
            AgentPage.name(page: page, session: session, item: item, in: fleet)
        }
        #expect(name() == nil)
        #expect(name(nil, nil, .chats) == nil)
        #expect(name(nil, AgentSample.agent) == nil)
        #expect(name(nil, AgentSample.task) == "Add a dark theme")
        #expect(name(.skills, AgentSample.task) == Page.skills.title(in: fleet))
        #expect(name(nil, nil, .hub(.machines)) == HubSection.machines.title)
        #expect(name(nil, nil, .integrations) == "Integrations")
        let project = try #require(fleet.lists.projects.first)
        #expect(name(nil, nil, .project(project.id)) == project.name)
        #expect(name(.projectSettings(projectId: project.id)) == "\(project.name) Settings")
    }

    /// One draft for the agent, whichever session it runs in, and for no session of another's.
    @Test func theAgentsDraftFollowsItToAnotherSession() throws {
        let fleet = try AgentSample.fleet()
        let drafts = PromptDrafts(directory: temporaryProfile())
        drafts.save(.init(text: "Half a thought", images: []), for: PromptDrafts.agentKey)
        #expect(drafts.load(PromptDrafts.key(AgentSample.agent, in: fleet))?.text == "Half a thought")
        #expect(drafts.load(PromptDrafts.key(AgentSample.task, in: fleet)) == nil)
        var moved = AgentSample.machine()
        moved.sessions[0].personalAgent = nil
        moved.sessions[3].personalAgent = "p1"
        moved.sessions[3].chat = true
        fleet.setMachinesForTesting([moved])
        #expect(drafts.load(PromptDrafts.key(AgentSample.other, in: fleet))?.text == "Half a thought")
    }

    /// A session that turns out to be the agent's while it is open takes what was typed to the
    /// agent's draft, after what that held, and never empties it.
    @Test func anOpenComposerKeepsTheAgentsDraft() {
        let drafts = PromptDrafts(directory: temporaryProfile())
        let old = PromptDrafts.key(AgentSample.agent), agent = PromptDrafts.agentKey
        drafts.save(.init(text: "Half a thought", images: []), for: agent)
        #expect(drafts.carry(.init(text: "", images: []), from: old, to: agent).text == "Half a thought")
        #expect(drafts.load(agent)?.text == "Half a thought")
        #expect(drafts.carry(.init(text: "and more", images: []), from: old, to: agent).text == "Half a thought\n\nand more")
        #expect(drafts.load(agent)?.text == "Half a thought\n\nand more")
        #expect(drafts.load(old) == nil)
        // The comments on its passages come along too, in what the views show and on disk.
        let passage = PassageComment(message: "a", segment: "0", range: NSRange(location: 0, length: 4), quote: "Done", comment: "Is it?")
        drafts.passageComments(for: old).items = [passage]
        #expect(drafts.carry(.init(text: "", images: []), from: old, to: agent).comments == [passage])
        #expect(drafts.passageComments(for: agent).items == [passage])
        #expect(drafts.passageComments(for: old).items.isEmpty)
        #expect(drafts.load(agent)?.comments == [passage])
        drafts.passageComments(for: agent).items = []
        // It is the agent's no more: its draft stays behind.
        #expect(drafts.carry(.init(text: "Later", images: []), from: agent, to: old).isEmpty)
        #expect(drafts.load(agent)?.text == "Later")
    }

    /// The composer greets the agent by name at rest, and says what any session's does otherwise.
    @Test func theComposerIsAMessageToTheAgent() {
        var script = Script(), asking = Script(), working = Script()
        let rests = script.model([Chat.created])
        #expect(rests.agentHint([], activity: false, name: "Juniper") == "Message Juniper")
        let asks = asking.model([Chat.created] + AgentSample.waits([AgentSample.question()]))
        #expect(asks.agentHint([], activity: false, name: "Juniper") == asks.composerHint([], activity: false))
        let works = working.model([Chat.created] + Chat.turn("t1", [Chat.asks("t1", "Go on.")], [], ends: false))
        #expect(works.agentHint([], activity: false, name: "Juniper") == "Queue a follow-up…")
    }
}

#if os(macOS)
/// Draws each state of the agent's line, wide and as the iPhone has it, its chat, and both in the
/// window, in light and dark. Attaches each; with `HERDER_SCREENSHOT_DIR` set, also writes them
/// there as `agent-line-<what>-<appearance>.png`. Everything in them is made up.
@MainActor @Suite(.serialized) struct AgentLineScreenshotTests {
    private static let states = ["starting", "waiting", "ready", "working", "news", "question", "answer", "approval", "sign-in",
                                 "error", "limit"]

    private typealias Chat = AgentScript

    private static func fleet(_ state: String) throws -> Fleet {
        switch state {
        case "starting", "waiting":
            let fleet = try AgentSample.empty()
            var machine = AgentSample.machine()
            machine.sessions.removeFirst()
            fleet.setMachinesForTesting([machine])
            fleet.personalAgent = PersonalAgent(enabled: true, name: "Juniper", named: true, defaultName: "Collie", prompt: "",
                                                waiting: state == "waiting" ? "no machine marked 24/7 that has you on it is online" : nil)
            return fleet
        case "ready":
            let fleet = try AgentSample.fleet(AgentSample.answered)
            fleet.agentFollows = 5
            return fleet
        case "working":
            return try AgentSample.fleet(Chat.turn("t1", [Chat.asks("t1", "Get the release out.")], Chat.runs("t1"), ends: false))
        case "news":
            let fleet = try AgentSample.fleet(AgentSample.answered)
            // As the turn's end marks it on a device that has not shown it.
            fleet.observe(AgentSample.agent, before: .running, wasLoaded: true)
            return fleet
        case "question": return try AgentSample.fleet(AgentSample.waits([AgentSample.question()]))
        case "answer":
            return try AgentSample.fleet(AgentSample.waits([AgentSample.question("Which day should the release notes go out?",
                                                                 ["Today", "Tomorrow", "Friday"])]))
        case "approval": return try AgentSample.fleet(AgentSample.waits([AgentSample.approval]))
        case "sign-in": return try AgentSample.fleet([.sessionStatusChanged(status: .needsLogin, retryAt: nil)])
        case "error": return try AgentSample.fleet([.sessionStatusChanged(status: .error, retryAt: nil)])
        default: return try AgentSample.fleet([.sessionStatusChanged(status: .waitingForCapacity, retryAt: nil)])
        }
    }

    private static func access(open: Bool = false, page: String? = nil, added: String? = nil) -> AgentAccess {
        AgentAccess(open: .constant(open), added: .constant(added)) { page }
    }

    /// Every state one under the other: the wide line, then the iPhone's.
    @Test(arguments: ["dark", "light"])
    func drawsEveryState(appearance: String) async throws {
        let fleets = try Self.states.map(Self.fleet)
        let wide = VStack(spacing: Space.p12) {
            ForEach(fleets.indices, id: \.self) { index in AgentLineBar(fleet: fleets[index], toggle: {}, open: {}) }
        }
        try await shoot(wide.padding(.vertical, Space.p12), width: 900, height: 560, appearance: appearance, named: "states-mac")
        let narrow = VStack(spacing: Space.p12) {
            ForEach(fleets.indices, id: \.self) { index in
                AgentPill(fleet: fleets[index]) {}.frame(height: 48).background(Theme.field, in: .capsule)
            }
        }
        try await shoot(narrow.padding(Space.p12), width: 393, height: 690, appearance: appearance, named: "states-iphone")
    }

    /// The window with the line at its foot, then with the chat open at its right, and moved.
    @Test(arguments: ["closed", "question", "waiting", "ready", "images", "moved"], ["dark", "light"])
    func drawsTheWindow(what: String, appearance: String) async throws {
        let place = AgentPlace(right: what == "moved" ? 420 : 0, bottom: what == "moved" ? 60 : 0)
        UserDefaults.standard.set(place.right, forKey: AgentPlace.rightKey)
        UserDefaults.standard.set(place.bottom, forKey: AgentPlace.bottomKey)
        defer { for key in [AgentPlace.rightKey, AgentPlace.bottomKey] { UserDefaults.standard.removeObject(forKey: key) } }
        UserDefaults.standard.set(false, forKey: "sidebarCollapsed")
        defer { UserDefaults.standard.removeObject(forKey: "sidebarCollapsed") }
        let fleet = try Self.fleet(what == "closed" ? "news" : what == "moved" || what == "images" ? "ready" : what)
        let drafts = PromptDrafts(directory: temporaryProfile())
        if what == "images" {
            drafts.save(.init(text: "What is wrong here? [Image #1] [Image #2] ",
                              images: [try AgentSample.image(1, width: 640, height: 400), try AgentSample.image(2, width: 300, height: 400)]),
                        for: PromptDrafts.agentKey)
        }
        // The microphone is on the line of the fleet that is talked to.
        AgentVoice.shared.fleet = fleet
        defer { AgentVoice.shared.fleet = nil }
        let view = DesktopShell(fleet: fleet, sheet: .constant(nil), item: .constant(.board), pages: .constant(PageStack()),
                                session: .constant(AgentSample.task), draft: .constant(nil), people: FleetPeople(fleet: fleet),
                                opened: { _ in }, perform: { _ in },
                                agent: Self.access(open: what != "closed", page: "Add a dark theme"),
                                drafts: drafts)
        try await shoot(view, width: 1240, height: 760, appearance: appearance, named: "window-\(what)")
    }

    /// The chat alone, as the iPhone's sheet has it: at rest over a page, and with an approval.
    @Test(arguments: ["ready", "added", "approval", "waiting"], ["dark", "light"])
    func drawsTheChat(what: String, appearance: String) async throws {
        let page = "Add a dark theme"
        let panel = AgentPanel(fleet: try Self.fleet(what == "added" ? "ready" : what),
                               access: Self.access(open: true, page: page, added: what == "added" ? page : nil),
                               drafts: PromptDrafts(directory: temporaryProfile()))
        try await shoot(panel, width: 393, height: 760, appearance: appearance, named: "chat-\(what)")
    }

    /// What the composer says when a dictation brought no words, from calm to what needs the person.
    @Test(arguments: ["dark", "light"])
    func drawsDictationNotices(appearance: String) async throws {
        let notices = [DictationNotice(failure: .silence, error: "", key: "⌃⇧⌘ Space"),
                       DictationNotice(failure: .microphone, error: "Microphone in use by another app or a call."),
                       DictationNotice(failure: .recognition, error: "Speech recognition failed: no model for this language"),
                       DictationNotice(failure: .access, error: "Allow herder to use the microphone in System Settings.")]
        let view = VStack(alignment: .leading, spacing: Space.p12) {
            ForEach(notices.indices, id: \.self) { notices[$0].font(Theme.meta) }
        }
        try await shoot(view.padding(Space.p20), width: 420, height: 160, appearance: appearance, named: "dictation")
    }

    /// An image pasted or dropped anywhere in the chat is in its composer, marked in its text.
    @Test func theChatTakesImagesAnywhere() async throws {
        let drafts = PromptDrafts(directory: temporaryProfile())
        let panel = AgentPanel(fleet: try Self.fleet("ready"), access: Self.access(open: true), drafts: drafts)
        let host = NSHostingView(rootView: panel.frame(width: AgentPanel.size.width, height: AgentPanel.size.height))
        host.frame = NSRect(origin: .zero, size: AgentPanel.size)
        // The page goes on at the chat's right.
        let page = NSView(frame: NSRect(x: 0, y: 0, width: AgentPanel.size.width + 200, height: AgentPanel.size.height))
        page.addSubview(host)
        let window = NSWindow(contentRect: page.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = page
        func find(_ view: NSView) -> ImageCatcher.Catcher? {
            if let catcher = view as? ImageCatcher.Catcher { return catcher }
            for child in view.subviews { if let catcher = find(child) { return catcher } }
            return nil
        }
        let image = try AgentSample.image(1)
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        board.setData(image.data, forType: .png)
        #expect(await eventually {
            host.layoutSubtreeIfNeeded()
            return find(host)?.take(board) == true
        })
        #expect(await eventually {
            let kept = drafts.load(PromptDrafts.agentKey)
            return kept?.herderImages == [image] && kept?.text.contains("[Image #1]") == true
        })
        let catcher = try #require(find(host))
        #expect(catcher.registeredDraggedTypes.contains(.png))

        // ⌘V is the chat's unless a text is being written, or the page beside it has the keyboard.
        #expect(catcher.pastes(with: window) && catcher.pastes(with: nil))
        let text = NSTextView(frame: NSRect(x: 20, y: 20, width: 100, height: 40))
        host.addSubview(text)
        #expect(!catcher.pastes(with: text))
        text.isEditable = false
        #expect(catcher.pastes(with: text))
        let beside = NSView(frame: NSRect(x: AgentPanel.size.width + 50, y: 20, width: 100, height: 40))
        page.addSubview(beside)
        #expect(!catcher.pastes(with: beside))
        beside.isHidden = true
        #expect(!catcher.pastes(with: beside))
    }

    private func shoot(_ content: some View, width: CGFloat, height: CGFloat, appearance: String, named name: String) async throws {
        let dark = appearance == "dark"
        let root = content.frame(width: width, height: height, alignment: .top)
            .background(.ground)
            .environment(\.colorScheme, dark ? .dark : .light)
        let host = NSHostingView(rootView: root)
        host.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        host.frame = NSRect(x: 0, y: 0, width: width, height: height)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<8 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        let file = "agent-line-\(name)-\(appearance).png"
        Attachment.record(png, named: file)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(file))
        }
    }
}
#endif
