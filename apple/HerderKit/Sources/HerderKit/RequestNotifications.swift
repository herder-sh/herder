import Foundation
import UserNotifications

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
@MainActor final class RequestNotifier: NSObject, UNUserNotificationCenterDelegate {
    static let shared = RequestNotifier()

    private var alerts = RequestAlerts()

    func show(_ requests: [PendingRequest]) {
        let (post, withdraw) = alerts.update(requests, now: .now)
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

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        [.banner, .list, .sound]
    }
}
