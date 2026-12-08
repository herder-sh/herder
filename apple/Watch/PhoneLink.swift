import Foundation
import Observation
import Synchronization
import WatchConnectivity
import WatchKit
import WatchLink
import WidgetKit

/// The watch's only line to herder: the iPhone app, over WatchConnectivity. It asks once when
/// a screen opens; while the app is open the iPhone pushes what changes on the screen shown.
/// What it last showed it keeps, and opens on at once while it asks for what is new.
@MainActor
@Observable
final class PhoneLink: NSObject {
    enum Status: Equatable {
        case loading, ready
        /// The iPhone app did not answer for `giveUp`, or reaches no machine.
        case unavailable
    }

    private(set) var status = Status.loading
    /// Asking the iPhone for what is new; the screen shows what it had meanwhile.
    var refreshing: Bool { asking > 0 }
    private var asking = 0
    private(set) var sessions: [WatchSession] = []
    private(set) var replies: [String: WatchReply] = [:]
    /// Stands in for the iPhone, for the screenshots and previews.
    let demo: Bool
    /// What the screen shown last asked for, asked again once the iPhone is back in reach.
    private var shown = WatchRequest.sessions

    /// How long the iPhone has to answer one request: it may wake its app and connect first.
    static let patience: Duration = .seconds(15)
    /// How long a screen waits for the iPhone, asking again as it comes in reach, before it
    /// says it cannot reach it.
    static let giveUp: Duration = .seconds(18)

    /// The app's link, which the background tasks reach too.
    static let shared = PhoneLink(demo: Demo.on)

    init(demo: Bool = false) {
        self.demo = demo
        super.init()
        sessions = Demo.kept
        if !demo {
            if let kept = WatchShown.load(from: .standard) {
                sessions = kept.sessions
                replies = kept.replies
            }
            if WCSession.isSupported() {
                WCSession.default.delegate = self
                WCSession.default.activate()
            }
        }
    }

    /// Asks for the sessions to list.
    func open() async {
        await refresh(.sessions)
    }

    /// Asks for a session's latest reply.
    func open(_ id: String) async {
        await refresh(.reply(id: id))
    }

    /// Asks for what a screen shows, again each time the iPhone comes in reach and every two
    /// seconds, until it answers or `giveUp` has passed.
    private func refresh(_ request: WatchRequest) async {
        shown = request
        if status == .unavailable { status = .loading }
        asking += 1
        defer { asking -= 1 }
        // The demo's iPhone answers at once, or never.
        let deadline = ContinuousClock.now + (demo ? .zero : Self.giveUp)
        var answer = await ask(request)
        while answer == .unavailable, ContinuousClock.now < deadline, !Task.isCancelled {
            await reachOrWait(until: min(deadline, .now + .seconds(2)))
            answer = await ask(request)
        }
        apply(answer)
    }

    /// Waits until the iPhone comes in reach, or `deadline`.
    private func reachOrWait(until deadline: ContinuousClock.Instant) async {
        let unreachable = !WCSession.default.isReachable
        while ContinuousClock.now < deadline, !Task.isCancelled {
            try? await Task.sleep(for: .milliseconds(100))
            if unreachable, WCSession.default.isReachable { return }
        }
    }

    /// Sends `text` to a session; `.ok` once the iPhone has it.
    func send(_ text: String, to id: String) async -> WatchMessage {
        let answer = await ask(.send(id: id, text: text))
        // Working on it, until the iPhone tells otherwise.
        if answer == .ok { replies[id]?.state = .running }
        return answer
    }

    /// The words spoken in the recording at `file`, which the iPhone transcribes:
    /// `.transcript`, or why not.
    func transcribe(_ file: URL) async -> WatchMessage {
        if demo { return .transcript(Demo.sent) }
        guard let audio = try? Data(contentsOf: file) else { return .failed("Nothing was recorded.") }
        let id = UUID().uuidString
        let pieces = WatchSpeech.pieces(of: audio)
        for (index, piece) in pieces.enumerated() {
            let last = index == pieces.count - 1
            let answer = await ask(.speech(id: id, audio: piece, last: last), patience: last ? .seconds(40) : Self.patience)
            if last || answer != .ok { return answer }
        }
        return .unavailable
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
        case .ok, .failed, .transcript:
            return
        }
        if !demo { WatchShown(sessions: sessions, replies: replies).save(to: .standard) }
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

    private func ask(_ request: WatchRequest, patience: Duration = PhoneLink.patience) async -> WatchMessage {
        if demo { return await Demo.answer(request) }
        let session = WCSession.default
        // Activation completes moments after launch.
        for _ in 0..<20 where session.activationState != .activated {
            try? await Task.sleep(for: .milliseconds(100))
        }
        guard session.activationState == .activated, let data = try? WatchCoding.encode(request) else { return .unavailable }
        return await withCheckedContinuation { continuation in
            let answer = Answer(continuation)
            // `@Sendable`, or Swift makes these main-actor closures, as they are written in
            // one; WatchConnectivity calls them on its own queue, and Swift 6 traps the app there.
            session.sendMessageData(data, replyHandler: { @Sendable data in
                answer.resume((try? WatchCoding.decode(WatchMessage.self, from: data)) ?? .unavailable)
            }, errorHandler: { @Sendable _ in
                answer.resume(.unavailable)
            })
            Task {
                try? await Task.sleep(for: patience)
                answer.resume(.unavailable)
            }
        }
    }
}

extension PhoneLink {
    /// Asks again for what the screen shows, once it said the iPhone is out of reach.
    fileprivate func retryIfUnavailable() {
        guard status == .unavailable, !refreshing else { return }
        Task { await refresh(shown) }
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
    ) {
        Task { @MainActor in self.retryIfUnavailable() }
    }

    /// The iPhone came back in reach: a screen that gave up asks again.
    nonisolated func sessionReachabilityDidChange(_ session: WCSession) {
        guard session.isReachable else { return }
        Task { @MainActor in self.retryIfUnavailable() }
    }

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
