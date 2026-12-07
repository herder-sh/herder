import Foundation
import Testing
@testable import WatchLink

struct WatchListTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func session(_ id: String, _ state: WatchSession.State, minutesAgo: Double?) -> WatchSession {
        WatchSession(id: id, title: id, state: state, line: "",
                     updatedAt: minutesAgo.map { now.addingTimeInterval(-$0 * 60) })
    }

    @Test func needsYouComeFirstThenRunningThenTheRestEachNewestFirst() {
        let sessions = [
            session("idle-new", .idle, minutesAgo: 1),
            session("run-old", .running, minutesAgo: 30),
            session("needs-old", .needsYou, minutesAgo: 12),
            session("run-new", .running, minutesAgo: 4),
            session("needs-new", .needsYou, minutesAgo: 3),
            session("idle-unknown", .idle, minutesAgo: nil),
        ]
        #expect(WatchList.ordered(sessions).map(\.id) == [
            "needs-new", "needs-old", "run-new", "run-old", "idle-new", "idle-unknown",
        ])
    }

    @Test func theOldestIdleSessionsGoPastTheLimit() {
        let idle = (0..<20).map { session("idle-\($0)", .idle, minutesAgo: Double($0)) }
        let needs = session("needs", .needsYou, minutesAgo: 600)
        let listed = WatchList.ordered(idle + [needs])
        #expect(listed.count == WatchList.limit)
        #expect(listed.first?.id == "needs")
        #expect(listed.last?.id == "idle-13")
        #expect(WatchList.needsYou(idle + [needs]) == 1)
    }

    @Test func agesAreShort() {
        #expect(WatchAge.text(since: nil, now: now) == "")
        #expect(WatchAge.text(since: now.addingTimeInterval(20), now: now) == "now")
        #expect(WatchAge.text(since: now.addingTimeInterval(-30), now: now) == "now")
        #expect(WatchAge.text(since: now.addingTimeInterval(-3 * 60), now: now) == "3m")
        #expect(WatchAge.text(since: now.addingTimeInterval(-2 * 3600 - 60), now: now) == "2h")
        #expect(WatchAge.text(since: now.addingTimeInterval(-3 * 86400), now: now) == "3d")
        #expect(WatchAge.text(since: now.addingTimeInterval(-15 * 86400), now: now) == "2w")
    }
}

struct WatchProseTests {
    @Test func paragraphsJoinTheirSoftLineBreaks() {
        #expect(WatchProse.plain("The fleet link now\nnames the person.\n\n\nOne thing before the PR.")
            == "The fleet link now names the person.\n\nOne thing before the PR.")
    }

    @Test func codeBlocksDiffsAndTablesAreDropped() {
        let markdown = """
        Fixed it.

        ```diff
        - old
        + new
        ```

        | a | b |
        |---|---|
        | 1 | 2 |

        ~~~
        unclosed? no, closed
        ~~~
        ---
        CI is green.
        """
        #expect(WatchProse.plain(markdown) == "Fixed it.\n\nCI is green.")
        #expect(WatchProse.plain("Before\n```swift\nlet x = 1") == "Before")
    }

    @Test func inlineCodeStaysAsText() {
        #expect(WatchProse.plain("keep the old `/fleet` response, or drop `**it**`?")
            == "keep the old /fleet response, or drop **it**?")
        #expect(WatchProse.plain("a lone ` backtick") == "a lone ` backtick")
    }

    @Test func marksAreDropped() {
        #expect(WatchProse.plain("## Summary ##") == "Summary")
        #expect(WatchProse.plain("**Bold**, *italic*, _also_, ~~gone~~ and __strong__")
            == "Bold, italic, also, gone and strong")
        #expect(WatchProse.plain("See [the PR](https://x.dev/pr/604) or <https://herder.sh>, ![logo](a.png)")
            == "See the PR or https://herder.sh, logo")
        #expect(WatchProse.plain("> quoted\n> more") == "quoted more")
    }

    @Test func wordsWithMarksInsideThemStay() {
        #expect(WatchProse.plain("snake_case_name and 2*3*4 stay") == "snake_case_name and 2*3*4 stay")
    }

    @Test func listItemsKeepALineEach() {
        #expect(WatchProse.plain("Done:\n- one\n* two\n  goes on\n+ [x] three\n1. first\n2) second\nAfter")
            == "Done:\n• one\n• two goes on\n• three\n1. first\n2) second\nAfter")
    }

    @Test func aLongReplyIsCutAtAWord() {
        let text = String(repeating: "word ", count: 400)
        let plain = WatchProse.plain(text)
        #expect(plain.count <= WatchProse.limit + 1)
        #expect(plain.hasSuffix("word…"))
        #expect(WatchProse.capped("one two, three", limit: 9) == "one two…")
    }

    @Test func theTailIsTheLastSentencesThatFit() {
        let reply = "The fleet link now names the person and their passkey. One thing before the PR: "
            + "keep the old /fleet response, or drop it? Clients below API 21 would break."
        #expect(WatchProse.tail(reply) == "…Clients below API 21 would break.")
        #expect(WatchProse.tail("Short.") == "Short.")
        #expect(WatchProse.tail(String(repeating: "a ", count: 50), limit: 9) == "…a a a a")
    }
}

struct WatchCodingTests {
    @Test func requestsAndMessagesRoundTrip() throws {
        let requests: [WatchRequest] = [.sessions, .reply(id: "h/s"), .send(id: "h/s", text: "Drop it."), .closed,
                                       .speech(id: "r1", audio: Data([1, 2, 3]), last: true)]
        for request in requests {
            #expect(try WatchCoding.decode(WatchRequest.self, from: WatchCoding.encode(request)) == request)
        }
        let session = WatchSession(id: "h/s", title: "p22-fleet-link", state: .needsYou, line: "Keep it?",
                                   updatedAt: Date(timeIntervalSince1970: 1_800_000_000))
        let messages: [WatchMessage] = [
            .sessions([session]),
            .reply(WatchReply(id: "h/s", title: "p22-fleet-link", state: .running, text: "Hi")),
            .transcript("Drop it."), .ok, .failed("refused"), .unavailable,
        ]
        for message in messages {
            #expect(try WatchCoding.decode(WatchMessage.self, from: WatchCoding.encode(message)) == message)
        }
    }

    @Test func idsSplitIntoTheirMachineAndSession() {
        #expect(WatchSession.id(host: "h1", session: "s1") == "h1/s1")
        #expect(WatchSession.parts(of: "h1/s1")?.host == "h1")
        #expect(WatchSession.parts(of: "h1/s1")?.session == "s1")
        #expect(WatchSession.parts(of: "nothing") == nil)
        #expect(WatchSession.parts(of: "/s1") == nil)
    }
}

struct WatchSnapshotTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func waiting(_ title: String, minutesAgo: Double) -> WatchSession {
        WatchSession(id: "h/\(title)", title: title, state: .needsYou, line: "",
                     updatedAt: now.addingTimeInterval(-minutesAgo * 60))
    }

    @Test func itCountsWhatWaitsForYouAndNamesTheNewestTwo() {
        let sessions = [
            waiting("fix-login-flake", minutesAgo: 12),
            WatchSession(id: "h/run", title: "run", state: .running, line: "", updatedAt: now),
            waiting("p22-fleet-link", minutesAgo: 3),
            waiting("old", minutesAgo: 90),
        ]
        let snapshot = WatchSnapshot.of(sessions)
        #expect(snapshot.needsYou == 3)
        #expect(snapshot.first.map(\.title) == ["p22-fleet-link", "fix-login-flake"])
        #expect(WatchSnapshot.of([]) == WatchSnapshot(needsYou: 0, first: []))
    }

    @Test func onlyTheCountOrTheTitlesChangeTheWidget() {
        let shown = WatchSnapshot.of([waiting("a", minutesAgo: 3), waiting("b", minutesAgo: 5)])
        let older = WatchSnapshot.of([waiting("a", minutesAgo: 30), waiting("b", minutesAgo: 50)])
        #expect(!older.differs(from: shown))
        #expect(WatchSnapshot.of([waiting("a", minutesAgo: 3)]).differs(from: shown))
        #expect(WatchSnapshot.of([waiting("c", minutesAgo: 1), waiting("a", minutesAgo: 3)]).differs(from: shown))
        #expect(shown.differs(from: nil))
    }

    @Test func itIsKeptInTheDefaults() throws {
        let defaults = try #require(UserDefaults(suiteName: "WatchSnapshotTests-\(UUID().uuidString)"))
        let snapshot = WatchSnapshot.of([waiting("a", minutesAgo: 3)])
        #expect(WatchSnapshot.load(from: defaults) == nil)
        #expect(snapshot.save(to: defaults))
        #expect(WatchSnapshot.load(from: defaults) == snapshot)
        #expect(!snapshot.save(to: defaults))
    }
}

struct WatchSpeechTests {
    @Test func aRecordingGoesInPiecesAndComesBackWhole() {
        let audio = Data((0..<250).map { UInt8($0) })
        let pieces = WatchSpeech.pieces(of: audio, size: 100)
        #expect(pieces.map(\.count) == [100, 100, 50])
        var gathered = WatchSpeechPieces()
        #expect(gathered.add(pieces[0], of: "r1", last: false) == nil)
        #expect(gathered.add(pieces[1], of: "r1", last: false) == nil)
        #expect(gathered.add(pieces[2], of: "r1", last: true) == audio)
        // A recording with nothing in it still says it is done.
        #expect(WatchSpeech.pieces(of: Data()) == [Data()])
        #expect(gathered.add(Data(), of: "r2", last: true) == Data())
    }

    @Test func anotherRecordingDropsTheUnfinishedOne() {
        var gathered = WatchSpeechPieces()
        #expect(gathered.add(Data([1, 2]), of: "r1", last: false) == nil)
        #expect(gathered.add(Data([3]), of: "r2", last: true) == Data([3]))
    }

    @Test func aWholePieceFitsOneMessage() throws {
        let piece = Data(repeating: 0xAB, count: WatchSpeech.pieceSize)
        let message = try WatchCoding.encode(WatchRequest.speech(id: UUID().uuidString, audio: piece, last: false))
        #expect(message.count < 60_000)
    }
}

struct WatchShownTests {
    @Test func itKeepsTheRepliesOfListedSessionsOnly() throws {
        let defaults = try #require(UserDefaults(suiteName: "WatchShownTests-\(UUID().uuidString)"))
        let listed = WatchSession(id: "h/a", title: "a", state: .needsYou, line: "Keep it?", updatedAt: nil)
        let shown = WatchShown(
            sessions: [listed],
            replies: [
                "h/a": WatchReply(id: "h/a", title: "a", state: .needsYou, text: "Keep it?"),
                "h/gone": WatchReply(id: "h/gone", title: "gone", state: .idle, text: "Bye"),
            ])
        #expect(shown.replies.keys.sorted() == ["h/a"])
        #expect(WatchShown.load(from: defaults) == nil)
        shown.save(to: defaults)
        #expect(WatchShown.load(from: defaults) == shown)
    }
}
