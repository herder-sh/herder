import Foundation
import Herder
import OSLog
import UserNotifications
#if os(iOS)
import UIKit
#endif

/// The hub's push notifications (`herder_protocol::push`): a session that needs you, or
/// answered your prompt. Each carries the session's host and id, so its Reply action, typed or
/// dictated on the iPhone or the Apple Watch, goes to that session as a prompt, and Open, or a
/// tap, shows it.
enum SessionPush {
    /// The category the hub's pushes name (`PUSH_CATEGORY`).
    static let category = "SESSION_REPLY"
    /// The text action that sends a reply.
    static let reply = "REPLY"
    /// The action that opens the session.
    static let open = "OPEN"
    /// How long a reply from a notification may take to reach its machine: within the
    /// time iOS gives an action in the background.
    static let replyWithin = Duration.seconds(25)

    /// The categories the app registers: the hub's, with Reply and Open.
    static var categories: Set<UNNotificationCategory> {
        let reply = UNTextInputNotificationAction(
            identifier: reply, title: "Reply", options: [],
            textInputButtonTitle: "Send", textInputPlaceholder: "Reply")
        let open = UNNotificationAction(identifier: open, title: "Open", options: [.foreground])
        return [UNNotificationCategory(identifier: category, actions: [reply, open], intentIdentifiers: [], options: [])]
    }

    /// The session a notification is about: a push names it in its custom data (`host_id`,
    /// `session_id`); a request's local notification in its thread, `host/session`.
    static func session(userInfo: [AnyHashable: Any], thread: String) -> SessionKey? {
        if let host = userInfo["host_id"] as? String, let session = userInfo["session_id"] as? String,
           !host.isEmpty, !session.isEmpty {
            return SessionKey(hostId: host, sessionId: session)
        }
        let parts = thread.split(separator: "/", omittingEmptySubsequences: false)
        guard parts.count == 2, !parts[0].isEmpty, !parts[1].isEmpty else { return nil }
        return SessionKey(hostId: String(parts[0]), sessionId: String(parts[1]))
    }

    /// The prompt a reply sends: its text without surrounding blanks; `nil` when nothing is left.
    static func prompt(_ text: String) -> String? {
        let prompt = text.trimmingCharacters(in: .whitespacesAndNewlines)
        return prompt.isEmpty ? nil : prompt
    }

    static let logger = Logger(subsystem: "sh.herder", category: "push")

    /// An APNs device token as the hub takes it: lowercase hex.
    static func hex(_ token: Data) -> String {
        token.map { String(format: "%02x", $0) }.joined()
    }

    /// Where the hub pushes to this build: a build signed for development gets its token from
    /// APNs' sandbox, any other, TestFlight's and the App Store's, from production.
    static var environment: PushEnvironment {
        #if DEBUG
        .sandbox
        #else
        .production
        #endif
    }
}

#if os(iOS)
/// Hands the app's APNs device token to its hubs, and has `RequestNotifier` answer
/// notifications from the app's launch on, so a tap or a reply that launches the app reaches it.
public final class PushAppDelegate: NSObject, UIApplicationDelegate {
    override public init() { super.init() }

    public func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
    ) -> Bool {
        RequestNotifier.shared.start()
        return true
    }

    public func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        RequestNotifier.shared.registered(token: deviceToken)
    }

    public func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: any Error) {
        SessionPush.logger.error("cannot register for push notifications: \(describe(error), privacy: .public)")
    }
}
#endif
