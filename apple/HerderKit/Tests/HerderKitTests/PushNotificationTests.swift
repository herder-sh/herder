import Foundation
import Herder
@testable import HerderKit
import Testing
import UserNotifications

struct PushNotificationTests {
    @Test func theHubsCategoryRepliesWithTextAndOpens() throws {
        let categories = SessionPush.categories
        #expect(categories.count == 1)
        let category = try #require(categories.first)
        #expect(category.identifier == "SESSION_REPLY")
        #expect(category.actions.map(\.identifier) == [SessionPush.reply, SessionPush.open])
        let reply = try #require(category.actions.first as? UNTextInputNotificationAction)
        #expect(reply.title == "Reply")
        // A reply is sent from where it was dictated, without opening the app.
        #expect(!reply.options.contains(.foreground))
        #expect(category.actions[1].options.contains(.foreground))
    }

    @Test func aPushOrARequestsNotificationNamesItsSession() {
        let key = SessionKey(hostId: "devbox", sessionId: "01JABC")
        let push: [AnyHashable: Any] = ["host_id": "devbox", "session_id": "01JABC", "aps": [String: Any]()]
        let pushed = SessionPush.session(userInfo: push, thread: "01JABC")
        #expect(pushed == key)
        // A request's local notification names it in its thread.
        #expect(SessionPush.session(userInfo: [:], thread: "devbox/01JABC") == key)
        #expect(SessionPush.session(userInfo: [:], thread: "01JABC") == nil)
        #expect(SessionPush.session(userInfo: ["host_id": "devbox"], thread: "") == nil)
    }

    /// Its Reply would answer the agent's waiting question from a locked iPhone.
    @MainActor @Test func theControlsAnswerHasNoReply() {
        let agent = SessionKey(hostId: "studio", sessionId: "01JABC")
        let content = RequestNotifier.content(of: "It is merged.", from: "Juniper", in: agent)
        #expect(content.title == "Juniper" && content.body == "It is merged.")
        #expect(content.categoryIdentifier.isEmpty)
        #expect(SessionPush.session(userInfo: content.userInfo, thread: content.threadIdentifier) == agent)
    }

    @Test func aReplyIsItsTextAsAPrompt() {
        #expect(SessionPush.prompt("  Ship it.\n") == "Ship it.")
        #expect(SessionPush.prompt(" \n ") == nil)
    }

    @Test func theTokenGoesAsHex() {
        #expect(SessionPush.hex(Data([0x00, 0xab, 0x10, 0xff])) == "00ab10ff")
    }

    @Test @MainActor func aReplyThatTakesTooLongIsSaidSo() async {
        let slow = await RequestNotifier.within(.milliseconds(20)) {
            try? await Task.sleep(for: .seconds(5))
            return nil
        } timedOut: {
            "late"
        }
        #expect(slow == "late")
        let quick = await RequestNotifier.within(.seconds(5)) { "refused" } timedOut: { "late" }
        #expect(quick == "refused")
    }
}
