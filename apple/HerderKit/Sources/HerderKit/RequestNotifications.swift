import Foundation
import Herder
import UserNotifications
#if os(iOS)
import UIKit
#endif

/// Which notifications the requests waiting for the user call for: one for each request that
/// starts waiting, any session's, an agent another session spawned included, and none left
/// for a request answered. A request already waiting long before the app saw it is not news:
/// the Board's Needs you shows it.
struct RequestAlerts {
    /// How recent a request must be to notify of it.
    static let fresh: TimeInterval = 10 * 60

    /// The requests seen waiting, by id.
    private var known: Set<String> = []

    /// What changed with `requests` now waiting: the requests to notify of, and the ids of the
    /// notifications to withdraw, their requests answered.
    mutating func update(_ requests: [PendingRequest], now: Date) -> (post: [PendingRequest], withdraw: [String]) {
        let ids = Set(requests.map(\.id))
        let post = requests.filter { !known.contains($0.id) && now.timeIntervalSince($0.since) < Self.fresh }
        let withdraw = known.subtracting(ids).sorted()
        known = ids
        return (post, withdraw)
    }

    /// What a request's notification says: the session asking, then what it asks.
    static func content(of request: PendingRequest) -> (title: String, subtitle: String, body: String) {
        let body = switch request.kind {
        case .approval(let summary): summary
        case .question(let text, _, _): text
        }
        let asks = request.isQuestion ? "asks you" : "needs your approval"
        return ("\(request.session.title) \(asks)", request.session.machine, body)
    }
}

/// Posts `RequestAlerts`' notifications, and keeps the app's badge at how many requests wait.
/// Shown while the app is open too, as a banner: the request may be another session's.
///
/// It answers every notification of the app, the hub's pushes (`SessionPush`) too: a tap or
/// Open shows the session, a Reply sends it what was typed or dictated. Once the hubs push to
/// this device, a top-level session's request is theirs to notify of, not this device's: the
/// push comes even while the app is not running.
@MainActor final class RequestNotifier: NSObject, UNUserNotificationCenterDelegate {
    static let shared = RequestNotifier()

    private var alerts = RequestAlerts()
    /// Whether this device gave its hubs its push token.
    private var pushing = false
    /// Whether it asked to push notifications yet, this launch.
    private var askedForPush = false

    /// Off for a profile of its own (`HERDER_PROFILE`) and a UI test's fake fleet
    /// (`HERDER_FAKE_FLEET`), as `DiagnosticsSwitch` asks nothing there: the system's prompt to
    /// allow notifications would cover what the test taps.
    private let enabled: Bool = {
        let environment = ProcessInfo.processInfo.environment
        return environment["HERDER_PROFILE"] == nil && environment["HERDER_FAKE_FLEET"] == nil
    }()

    /// Answers the app's notifications from now on, with the hub's category's actions.
    func start() {
        guard enabled else { return }
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        center.setNotificationCategories(SessionPush.categories)
    }

    /// Asks to show notifications, once this device has a machine to hear from, and has APNs
    /// give the app its device token, for `registered(token:)`.
    func askForPush() {
        guard enabled, !askedForPush else { return }
        askedForPush = true
        start()
        #if os(iOS)
        Task {
            let center = UNUserNotificationCenter.current()
            guard (try? await center.requestAuthorization(options: [.alert, .sound, .badge])) == true else { return }
            UIApplication.shared.registerForRemoteNotifications()
        }
        #endif
    }

    /// Has the fleet's hubs push to this device's `token`.
    func registered(token: Data) {
        guard case .opened(let fleet) = HerderScene.opened else { return }
        let registration = PushRegistration(
            token: SessionPush.hex(token), environment: SessionPush.environment,
            topic: Bundle.main.bundleIdentifier ?? "sh.herder.Herder")
        Task {
            do {
                try await fleet.client.setPush(registration: registration)
                pushing = true
            } catch {
                SessionPush.logger.error("cannot hand the hubs this device's push token: \(describe(error), privacy: .public)")
            }
        }
    }

    /// Notifies of `requests` that start waiting; `hubs` is whether the fleet has a hub, which
    /// pushes top-level sessions' requests to this device once it registered.
    func show(_ requests: [PendingRequest], hubs: Bool = false) {
        guard enabled else { return }
        let (news, withdraw) = alerts.update(requests, now: .now)
        let post = pushing && hubs ? news.filter { $0.session.depth > 0 } : news
        let count = requests.count
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        if !withdraw.isEmpty {
            center.removeDeliveredNotifications(withIdentifiers: withdraw)
            center.removePendingNotificationRequests(withIdentifiers: withdraw)
        }
        Task {
            // Asked once, when there is first something to show; answered from then on.
            guard count > 0 || !withdraw.isEmpty,
                  (try? await center.requestAuthorization(options: [.alert, .sound, .badge])) == true
            else { return }
            try? await center.setBadgeCount(count)
            for request in post {
                let said = RequestAlerts.content(of: request)
                let content = UNMutableNotificationContent()
                content.title = said.title
                content.subtitle = said.subtitle
                content.body = said.body
                content.sound = .default
                content.threadIdentifier = "\(request.session.key.hostId)/\(request.session.key.sessionId)"
                try? await center.add(UNNotificationRequest(identifier: request.id, content: content, trigger: nil))
            }
        }
    }

    /// Tells of the `answer` of the person's agent, `name`. iOS shows its words on a locked iPhone
    /// only where the person lets it. A hub's push of the same answer takes its place: both go by
    /// the session's id. This one has no Reply, which would answer a question of the agent's that
    /// waits, from a locked iPhone too.
    func answered(_ answer: String, from name: String, of agent: SessionKey) async {
        guard enabled else { return }
        try? await UNUserNotificationCenter.current().add(UNNotificationRequest(
            identifier: agent.sessionId, content: Self.content(of: answer, from: name, in: agent), trigger: nil))
    }

    static func content(of answer: String, from name: String, in agent: SessionKey) -> UNNotificationContent {
        let content = UNMutableNotificationContent()
        content.title = name
        content.body = answer
        content.sound = .default
        content.threadIdentifier = "\(agent.hostId)/\(agent.sessionId)"
        return content
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        [.banner, .list, .sound]
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
    ) async {
        let content = response.notification.request.content
        guard let key = SessionPush.session(userInfo: content.userInfo, thread: content.threadIdentifier) else { return }
        let action = response.actionIdentifier
        let text = (response as? UNTextInputNotificationResponse)?.userText
        await answer(action, about: key, text: text)
    }

    /// Does what the notification's `action` asks of `key`'s session.
    private func answer(_ action: String, about key: SessionKey, text: String?) async {
        guard case .opened(let fleet) = HerderScene.opened else { return }
        switch action {
        case UNNotificationDismissActionIdentifier:
            return
        case SessionPush.reply:
            guard let prompt = SessionPush.prompt(text ?? "") else { return }
            await reply(prompt, to: key, in: fleet)
        default:
            fleet.revealed = key
        }
    }

    /// Sends `prompt` to `key`'s session, within the time iOS gives a notification's action;
    /// a reply that does not get there in time is said so, in a notification of its own.
    private func reply(_ prompt: String, to key: SessionKey, in fleet: Fleet) async {
        #if os(iOS)
        let background = UIApplication.shared.applicationState != .active
        #else
        let background = false
        #endif
        // Woken in the background for the action, the client is still asleep.
        fleet.wake()
        let failure = await Self.within(SessionPush.replyWithin) {
            await fleet.reply(prompt, to: key)
        } timedOut: {
            "The machine could not be reached in time."
        }
        if background { fleet.suspend() }
        guard let failure else { return }
        let content = UNMutableNotificationContent()
        content.title = "Reply not sent"
        content.body = failure
        content.threadIdentifier = "\(key.hostId)/\(key.sessionId)"
        try? await UNUserNotificationCenter.current().add(
            UNNotificationRequest(identifier: "reply-\(key.hostId)/\(key.sessionId)", content: content, trigger: nil))
    }

    /// What `work` gives, or `timedOut`'s answer once `limit` passes first; `work` goes on.
    static func within(
        _ limit: Duration, _ work: @escaping @Sendable @MainActor () async -> String?,
        timedOut: @escaping @Sendable @MainActor () -> String?
    ) async -> String? {
        await withCheckedContinuation { (continuation: CheckedContinuation<String?, Never>) in
            let once = Once(continuation)
            Task { @MainActor in once.resume(await work()) }
            Task { @MainActor in
                try? await Task.sleep(for: limit)
                once.resume(timedOut())
            }
        }
    }
}

/// Resumes a continuation the first time only.
private final class Once: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<String?, Never>?

    init(_ continuation: CheckedContinuation<String?, Never>) { self.continuation = continuation }

    func resume(_ value: String?) {
        lock.lock()
        let continuation = self.continuation
        self.continuation = nil
        lock.unlock()
        continuation?.resume(returning: value)
    }
}
