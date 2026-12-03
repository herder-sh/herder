import Foundation
import Observation
import Synchronization
import WatchConnectivity
import WatchKit
import WatchLink
import WidgetKit

/// The watch's only line to herder: the iPhone app, over WatchConnectivity. It asks once when
/// a screen opens; while the app is open the iPhone pushes what changes on the screen shown.
@MainActor
@Observable
final class PhoneLink: NSObject {
    enum Status: Equatable {
        case loading, ready
        /// The iPhone app did not answer, or reaches no machine.
        case unavailable
    }

    private(set) var status = Status.loading
    private(set) var sessions: [WatchSession] = []
    private(set) var replies: [String: WatchReply] = [:]
    /// Stands in for the iPhone, for the screenshots and previews.
    private let demo: Bool

    /// How long the iPhone has to answer.
    static let patience: Duration = .seconds(10)

    /// The app's link, which the background tasks reach too.
    static let shared = PhoneLink(demo: Demo.on)

    init(demo: Bool = false) {
        self.demo = demo
        super.init()
        if !demo, WCSession.isSupported() {
            WCSession.default.delegate = self
            WCSession.default.activate()
        }
    }

    /// Asks for the sessions to list.
    func open() async {
        if sessions.isEmpty { status = .loading }
        apply(await ask(.sessions))
    }

    /// Asks for a session's latest reply.
    func open(_ id: String) async {
        apply(await ask(.reply(id: id)))
    }

    /// Sends `text` to a session; `.ok` once the iPhone has it.
    func send(_ text: String, to id: String) async -> WatchMessage {
        let answer = await ask(.send(id: id, text: text))
        switch answer {
        case .ok:
            // Working on it, until the iPhone tells otherwise.
            replies[id]?.state = .running
        case .unavailable:
            status = .unavailable
        default: break
        }
        return answer
    }

    /// The app closed: the iPhone stops pushing.
    func close() {
        guard !demo, WCSession.default.activationState == .activated, WCSession.default.isReachable,
              let data = try? WatchCoding.encode(WatchRequest.closed) else { return }
        WCSession.default.sendMessageData(data, replyHandler: nil, errorHandler: nil)
    }

    private func apply(_ message: WatchMessage) {
        switch message {
        case .sessions(let sessions):
            self.sessions = sessions
            status = .ready
            if !demo { Self.keepForWidget(WatchSnapshot.of(sessions)) }
        case .reply(let reply):
            // The session answered while you watched: a tap, as its notification would.
            if replies[reply.id]?.state == .running, reply.state != .running { WKInterfaceDevice.current().play(.notification) }
            replies[reply.id] = reply
            status = .ready
        case .unavailable:
            status = .unavailable
        case .ok, .failed:
            break
        }
    }

    /// Keeps the widget's snapshot in the App Group, and reloads the widget when it shows
    /// something else now: its count or its sessions.
    nonisolated static func keepForWidget(_ snapshot: WatchSnapshot) {
        if snapshot.save(to: UserDefaults(suiteName: WatchSnapshot.appGroup)) {
            WidgetCenter.shared.reloadAllTimelines()
        }
    }

    /// Keeps the app running in the background until WatchConnectivity has handed over what the
    /// iPhone sent meanwhile, as the widget's snapshot.
    func receivePending() async {
        guard !demo, WCSession.isSupported() else { return }
        let session = WCSession.default
        for _ in 0..<50 where session.activationState != .activated || session.hasContentPending {
            try? await Task.sleep(for: .milliseconds(100))
        }
    }

    private func ask(_ request: WatchRequest) async -> WatchMessage {
        if demo { return Demo.answer(request) }
        let session = WCSession.default
        // Activation completes moments after launch.
        for _ in 0..<20 where session.activationState != .activated {
            try? await Task.sleep(for: .milliseconds(100))
        }
        guard session.activationState == .activated, let data = try? WatchCoding.encode(request) else { return .unavailable }
        return await withCheckedContinuation { continuation in
            let answer = Answer(continuation)
            session.sendMessageData(data, replyHandler: { data in
                answer.resume((try? WatchCoding.decode(WatchMessage.self, from: data)) ?? .unavailable)
            }, errorHandler: { _ in
                answer.resume(.unavailable)
            })
            Task {
                try? await Task.sleep(for: Self.patience)
                answer.resume(.unavailable)
            }
        }
    }
}

/// An answer that comes once: the iPhone's, its error or the timeout, whichever is first.
private final class Answer: Sendable {
    private let continuation: Mutex<CheckedContinuation<WatchMessage, Never>?>

    init(_ continuation: CheckedContinuation<WatchMessage, Never>) {
        self.continuation = Mutex(continuation)
    }

    func resume(_ message: WatchMessage) {
        let pending = continuation.withLock { continuation in
            defer { continuation = nil }
            return continuation
        }
        pending?.resume(returning: message)
    }
}

extension PhoneLink: WCSessionDelegate {
    nonisolated func session(
        _ session: WCSession, activationDidCompleteWith activationState: WCSessionActivationState, error: (any Error)?
    ) {}

    /// The widget's snapshot, which the iPhone sends as the sessions waiting for you change.
    nonisolated func session(_ session: WCSession, didReceiveUserInfo userInfo: [String: Any]) {
        guard let data = userInfo[WatchSnapshot.key] as? Data,
              let snapshot = try? WatchCoding.decode(WatchSnapshot.self, from: data) else { return }
        Self.keepForWidget(snapshot)
    }

    /// What the iPhone pushes while the app is open.
    nonisolated func session(_ session: WCSession, didReceiveMessageData messageData: Data) {
        guard let message = try? WatchCoding.decode(WatchMessage.self, from: messageData) else { return }
        Task { @MainActor in self.apply(message) }
    }
}
