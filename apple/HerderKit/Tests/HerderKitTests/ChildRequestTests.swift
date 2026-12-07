import Foundation
import Herder
@testable import HerderKit
import Testing

/// An agent another session spawned asks the user, not its parent: its request shows on the
/// parent, in the Board's Needs you and as a notification, and is answered from there.
struct ChildRequestTests {
    private static func approval(_ id: String, _ summary: String) -> EventBody {
        .approvalRequested(approvalId: id, turnId: "t", toolCallId: "i", summary: summary, routedTo: .user,
                           reason: nil, secret: nil, secretRequest: nil)
    }

    /// A lead, its agent waiting on an approval, that agent's own agent asking a question, and a
    /// session of no tree waiting too.
    static func tree() -> Lists {
        var lead = Script("01A")
        var agent = Script("01B")
        var subagent = Script("01C")
        var other = Script("01D")
        let sessions = [
            lead.key: lead.model([created(task: "Lead")]),
            agent.key: agent.model([created(task: "Fix the build", parent: "01A"), approval("a", "cargo test --workspace")]),
            subagent.key: subagent.model([
                created(task: "Check the docs", parent: "01B"),
                .turnStarted(turnId: "t"),
                .questionAsked(questionId: "q", turnId: "t", text: "Which page?", choices: [], multiSelect: false,
                               routedTo: .user, reason: nil),
            ]),
            other.key: other.model([created(task: "Solo"), approval("o", "rm build")]),
        ]
        return Lists(machines: [machine("host-a", name: "a", sessions: ["01A", "01B", "01C", "01D"])], sessions: sessions)
    }

    @Test func aParentShowsWhatItsAgentsAndTheirsWaitOnTheUserFor() {
        let lists = Self.tree()
        let lead = SessionKey(hostId: "host-a", sessionId: "01A")
        let shown = lists.requests(under: lead)
        #expect(Set(shown.map(\.requestId)) == ["a", "q"])
        #expect(shown.first { $0.requestId == "a" }?.session.title == "Fix the build")
        #expect(lists.requests(under: SessionKey(hostId: "host-a", sessionId: "01B")).map(\.requestId) == ["q"])
        #expect(lists.requests(under: SessionKey(hostId: "host-a", sessionId: "01D")).isEmpty)
    }

    @Test func needsYouListsAChildsRequestWithTheOthers() {
        #expect(Set(Self.tree().requests.map(\.requestId)) == ["a", "q", "o"])
    }

    @Test func allowingAChildsRequestFromItsParentAnswersTheChild() throws {
        let lists = Self.tree()
        let request = try #require(lists.requests(under: SessionKey(hostId: "host-a", sessionId: "01A"))
            .first { $0.requestId == "a" })
        guard case .answerApproval(let sessionId, let approvalId, let decision) = Fleet.approval(request, allow: true) else {
            Issue.record("not an approval's answer")
            return
        }
        #expect(sessionId == "01B")
        #expect(approvalId == "a")
        #expect(decision == .allow)
        guard case .answerApproval(_, _, let denied) = Fleet.approval(request, allow: false) else {
            Issue.record("not an approval's answer")
            return
        }
        #expect(denied == .deny)
    }

    @Test func aRequestThatStartsWaitingIsNotifiedOnceAndWithdrawnOnceAnswered() throws {
        let requests = Self.tree().requests
        let child = try #require(requests.first { $0.requestId == "a" })
        let now = child.since.addingTimeInterval(60)
        var alerts = RequestAlerts()
        let first = alerts.update(requests, now: now)
        #expect(Set(first.post.map(\.requestId)) == ["a", "q", "o"])
        #expect(first.withdraw.isEmpty)
        // Seen again, nothing new.
        let again = alerts.update(requests, now: now)
        #expect(again.post.isEmpty && again.withdraw.isEmpty)
        // The child's answered.
        let answered = alerts.update(requests.filter { $0.requestId != "a" }, now: now)
        #expect(answered.post.isEmpty)
        #expect(answered.withdraw == [child.id])
    }

    @Test func aRequestLongWaitingWhenTheAppOpensIsNoNews() {
        let requests = Self.tree().requests
        var alerts = RequestAlerts()
        let later = (requests.map(\.since).max() ?? .now).addingTimeInterval(RequestAlerts.fresh + 1)
        #expect(alerts.update(requests, now: later).post.isEmpty)
    }

    @Test func aChildsNotificationNamesTheAgentAndWhatItAsks() throws {
        let request = try #require(Self.tree().requests.first { $0.requestId == "a" })
        let said = RequestAlerts.content(of: request)
        #expect(said.title == "Fix the build needs your approval")
        #expect(said.subtitle == "a")
        #expect(said.body == "cargo test --workspace")
    }

    @Test func theCompactCardSaysWhatTheApprovalWantsToDo() throws {
        let requests = Self.tree().requests
        let first = try #require(requests.first { $0.requestId == "a" })
        // The fixture's summary names no tool: it is said as it is.
        #expect(first.plainAsk?.ask == .approve("cargo test --workspace"))
        func ask(_ summary: String) -> (ask: PlainAsk, detail: String?)? {
            PendingRequest(requestId: "b", session: first.session, kind: .approval(summary: summary),
                           since: first.since, age: first.age).plainAsk
        }
        // Claude's shell tool and Codex's command both read "wants to run <command>".
        #expect(ask("Bash: cargo test -p herder")?.ask == .run("cargo test -p herder"))
        #expect(ask("Bash: cargo test -p herder")?.detail == nil)
        #expect(ask("Run npm install")?.ask == .run("npm install"))
        #expect(ask("Run npm install: it needs the network")?.detail == "it needs the network")
        // Another tool goes by its name, its argument behind Details.
        #expect(ask("WebFetch: https://example.com")?.ask == .use("WebFetch"))
        #expect(ask("WebFetch: https://example.com")?.detail == "https://example.com")
        #expect(ask("Edit files")?.ask == .approve("Edit files"))
        // A question asks more than one line can.
        #expect(requests.first { $0.requestId == "q" }?.plainAsk == nil)
    }
}
