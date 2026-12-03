import Foundation
import Testing
import WatchLink
@testable import HerderKit

@MainActor
struct WatchViewTests {
    private func summary(_ id: String, _ state: SessionState, activity: String = "", depth: Int = 0,
                         minutesAgo: Double = 1) -> SessionSummary {
        SessionSummary(
            key: SessionKey(hostId: "h", sessionId: id), title: id, project: "app", branch: "", machine: "m",
            state: state, activity: activity, age: "", updatedAt: Date.now.addingTimeInterval(-minutesAgo * 60),
            depth: depth)
    }

    @Test func theWatchListsTopsAndAnySessionWaitingForYou() {
        var lists = Lists()
        lists.chats = [
            summary("idle", .idle, activity: "**Done.** PR is up", minutesAgo: 1),
            summary("running", .running, activity: "Editing Board.swift", minutesAgo: 2),
            summary("child", .running, depth: 1),
            summary("asking-child", .needsYou, activity: "Keep the old `/fleet` response?", depth: 1, minutesAgo: 3),
            summary("archived", .archived),
            summary("moved", .moved),
        ]
        let sessions = WatchView.sessions(lists)
        #expect(sessions.map(\.id) == ["h/asking-child", "h/running", "h/idle"])
        #expect(sessions.map(\.line) == ["Keep the old /fleet response?", "", "Done. PR is up"])
        #expect(sessions.map(\.state) == [.needsYou, .running, .idle])
    }

    @Test func aWorkingSessionsListDoesNotChangeWithinAMinute() {
        var lists = Lists()
        lists.chats = [summary("running", .running, activity: "Reading a file", minutesAgo: 2)]
        let before = WatchView.sessions(lists)
        lists.chats = [summary("running", .running, activity: "Editing a file", minutesAgo: 2 - 0.001)]
        let after = WatchView.sessions(lists)
        // The same minute, or the next one: the line is empty either way.
        #expect(before.map(\.line) == after.map(\.line))
        #expect(before.first?.updatedAt.map { $0.timeIntervalSince1970.truncatingRemainder(dividingBy: 60) } == 0)
    }

    @Test func theReplyIsTheLatestMessageAsProse() {
        let key = SessionKey(hostId: "h", sessionId: "s")
        var model = SessionModel(key: key)
        model.lastMessage = "The fleet link now names the person.\n\n```swift\nlet x = 1\n```\nKeep the old `/fleet`?"
        let reply = WatchView.reply(model, key: key)
        #expect(reply.id == "h/s")
        #expect(reply.text == "The fleet link now names the person.\n\nKeep the old /fleet?")
        #expect(WatchView.reply(nil, key: key).text.isEmpty)
        #expect(WatchView.key("h/s") == key)
    }
}
