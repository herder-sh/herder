import Foundation
import Herder
import Observation
import WatchLink
#if os(iOS)
import UIKit
import WatchConnectivity
#endif

/// What the watch app is shown of the fleet. The watch links no Rust: the iPhone app reads the
/// fleet for it, and `WatchBridge` carries what this builds.
enum WatchView {
    /// The sessions the watch lists: the top of each task, and any session that waits for you.
    /// A working session's line and age move with every event it streams, and the watch shows
    /// neither as they move ("Working…", whole minutes): they are left out, so the list it is
    /// sent changes only when something it shows does.
    static func sessions(_ lists: Lists) -> [WatchSession] {
        let summaries = lists.projects.flatMap(\.live) + lists.chats + lists.bots.flatMap(\.live)
        let sessions = summaries.compactMap { summary -> WatchSession? in
            guard let state = state(summary.state), summary.depth == 0 || state == .needsYou else { return nil }
            let minute = summary.updatedAt.map { Date(timeIntervalSince1970: ($0.timeIntervalSince1970 / 60).rounded(.down) * 60) }
            return WatchSession(
                id: id(summary.key), title: summary.title, state: state,
                line: state == .running ? "" : WatchProse.plain(summary.activity, limit: 200), updatedAt: minute)
        }
        return WatchList.ordered(sessions)
    }

    /// A session's state as the watch tells it; `nil` for one it does not list.
    static func state(_ state: SessionState) -> WatchSession.State? {
        switch state {
        case .needsYou: .needsYou
        case .running: .running
        case .waiting, .idle, .done, .error: .idle
        case .archived, .moved: nil
        }
    }

    static func id(_ key: SessionKey) -> String { WatchSession.id(host: key.hostId, session: key.sessionId) }

    static func key(_ id: String) -> SessionKey? {
        WatchSession.parts(of: id).map { SessionKey(hostId: $0.host, sessionId: $0.session) }
    }

    /// `model`'s latest reply as the watch reads it, with the question it waits on you for when
    /// the agent asked it apart from the reply.
    static func reply(_ model: SessionModel?, key: SessionKey) -> WatchReply {
        var text = model?.lastMessage ?? ""
        for pending in model?.forUser ?? [] {
            if case .question(let question, _, _) = pending.kind, !text.contains(question) {
                text += (text.isEmpty ? "" : "\n\n") + question
                break
            }
        }
        return WatchReply(
            id: id(key), title: model?.title ?? "", state: model.flatMap { state($0.state) } ?? .idle,
            text: WatchProse.plain(text))
    }
}

/// What the iPhone answers the watch from the fleet, on any platform, so the tests reach it.
/// The watch asks while this app is in the background, where iOS has frozen it and its client
/// sleeps: each answer wakes the client first, and waits a while for a machine.
@MainActor
enum WatchAnswers {
    /// How long a send or a fetch may take before the watch is answered without it: the watch
    /// gives up on an answer after ten seconds.
    static let patience = Duration.seconds(6)

    /// Whether `fleet` reaches a machine, waking its client, within `limit`.
    static func reaches(_ fleet: Fleet, within limit: Duration = patience) async -> Bool {
        if !connected(fleet) { fleet.wake() }
        let deadline = ContinuousClock.now + limit
        while !connected(fleet), ContinuousClock.now < deadline {
            try? await Task.sleep(for: .milliseconds(100))
        }
        return connected(fleet)
    }

    private static func connected(_ fleet: Fleet) -> Bool {
        fleet.machines.contains { $0.connection == .connected }
    }

    /// Sends `text` to session `id` as a notification's reply goes: queued behind a running
    /// turn, and held by the client for a machine out of reach until it connects. `.ok` once
    /// it is on its way, whether or not it got there within `limit`; `.failed` with the
    /// machine's words when it refused it.
    static func send(_ text: String, to id: String, in fleet: Fleet, within limit: Duration = patience) async -> WatchMessage {
        guard let key = WatchView.key(id) else { return .failed("This session is gone.") }
        if !connected(fleet) { fleet.wake() }
        let refusal = await within(limit) { await fleet.reply(text, to: key) }
        if case .some(.some(let refusal)) = refusal { return .failed(refusal) }
        return .ok
    }

    /// What `operation` returns, or `nil` once `limit` has passed first; it runs on regardless.
    static func within<T: Sendable>(
        _ limit: Duration, _ operation: @escaping @MainActor @Sendable () async -> T
    ) async -> T? {
        let work = Task { await operation() }
        return await withTaskGroup(of: T?.self) { group in
            group.addTask { await work.value }
            group.addTask {
                try? await Task.sleep(for: limit)
                return nil
            }
            let first = await group.next()
            group.cancelAll()
            return first.flatMap { $0 }
        }
    }
}

#if os(iOS)
/// Answers the watch app over WatchConnectivity from the fleet: the sessions to list, a
/// session's latest reply, and a prompt to send. While the watch app is open, pushes what it
/// shows as that changes, at most once a second; nothing once it closes or drops out of reach.
/// Sends its widget the sessions waiting for you as they change.
@MainActor
final class WatchBridge: NSObject {
    static let shared = WatchBridge()

    /// What the watch app shows now.
    private enum Shown: Equatable, Sendable {
        case closed, list, session(SessionKey)
    }

    private var fleet: Fleet?
    private var shown = Shown.closed {
        didSet {
            guard shown != oldValue else { return }
            followShown()
            holdAwake()
        }
    }
    /// The time iOS gives this app in the background while the watch app is open.
    private var awake = UIBackgroundTaskIdentifier.invalid
    /// The spoken reply the watch is sending, until it is whole.
    private var speech = WatchSpeechPieces()
    private var pushes: Task<Void, Never>?
    private var waiting: Task<Void, Never>?
    /// How often, at most, a change is pushed to the watch.
    static let pushEvery = Duration.seconds(1)
    /// How often, at most, the widget's snapshot goes to the watch: it has a budget.
    static let transferEvery = Duration.seconds(5)

    /// Answers the watch from `fleet` from now on; once for the process.
    func start(_ fleet: Fleet) {
        guard self.fleet == nil, WCSession.isSupported() else { return }
        self.fleet = fleet
        WCSession.default.delegate = self
        WCSession.default.activate()
        followWaiting(fleet)
    }

    /// Sends the watch's widget the sessions waiting for you as they change, while this app
    /// runs: the first through the queue, which has no budget, and each change after it as the
    /// complication's, which wakes the watch app at once while its budget lasts.
    private func followWaiting(_ fleet: Fleet) {
        waiting = Task { [weak self] in
            var sent: WatchSnapshot?
            await Self.follow({ Self.snapshot(of: fleet) }, every: Self.transferEvery) { snapshot in
                if let snapshot, snapshot.differs(from: sent), self?.transfer(snapshot, urgent: sent != nil) == true {
                    sent = snapshot
                }
            }
        }
    }

    /// The widget's snapshot; `nil` while this app reaches no machine, whose sessions may be old.
    private static func snapshot(of fleet: Fleet) -> WatchSnapshot? {
        guard fleet.machines.contains(where: { $0.connection == .connected }) else { return nil }
        return WatchSnapshot.of(WatchView.sessions(fleet.lists.all))
    }

    private func transfer(_ snapshot: WatchSnapshot, urgent: Bool) -> Bool {
        let session = WCSession.default
        guard session.activationState == .activated, session.isPaired, session.isWatchAppInstalled,
              let data = try? WatchCoding.encode(snapshot) else { return false }
        // Only the latest counts.
        for transfer in session.outstandingUserInfoTransfers { transfer.cancel() }
        let info = [WatchSnapshot.key: data]
        if urgent, session.isComplicationEnabled, session.remainingComplicationUserInfoTransfers > 0 {
            session.transferCurrentComplicationUserInfo(info)
        } else {
            session.transferUserInfo(info)
        }
        return true
    }

    func answer(_ request: WatchRequest) async -> WatchMessage {
        guard let fleet else { return .unavailable }
        switch request {
        case .closed:
            shown = .closed
            return .ok
        case .sessions:
            shown = .list
            guard await WatchAnswers.reaches(fleet) else { return .unavailable }
            return .sessions(WatchView.sessions(fleet.lists.all))
        case .reply(let id):
            guard let key = WatchView.key(id) else { return .failed("This session is gone.") }
            shown = .session(key)
            guard await WatchAnswers.reaches(fleet) else { return .unavailable }
            return .reply(await reply(key, of: fleet))
        case .send(let id, let text):
            if let key = WatchView.key(id) { shown = .session(key) }
            return await WatchAnswers.send(text, to: id, in: fleet)
        case .speech(let id, let audio, let last):
            guard let recording = speech.add(audio, of: id, last: last) else { return .ok }
            return await Self.transcript(of: recording)
        }
    }

    /// The words of a reply spoken on the watch, which has no speech recognition of its own.
    private static func transcript(of recording: Data) async -> WatchMessage {
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("watch-\(UUID().uuidString).m4a")
        defer { try? FileManager.default.removeItem(at: file) }
        do {
            try recording.write(to: file)
            return .transcript(try await Dictation.transcribe(file))
        } catch {
            return .failed("Your iPhone could not transcribe it: \(describe(error))")
        }
    }

    /// Keeps this app running while the watch app is open, though in the background, where iOS
    /// would freeze it moments after each answer: it pushes what the watch shows, and finishes
    /// sending what the watch sent. Once the watch app closes, the client sleeps again.
    private func holdAwake() {
        let app = UIApplication.shared
        if shown != .closed {
            guard awake == .invalid else { return }
            awake = app.beginBackgroundTask(withName: "watch") { [weak self] in
                // iOS calls it on the main thread, and ends the app unless the task ends now.
                MainActor.assumeIsolated { self?.shown = .closed }
            }
        } else {
            if app.applicationState != .active { fleet?.suspend() }
            guard awake != .invalid else { return }
            app.endBackgroundTask(awake)
            awake = .invalid
        }
    }

    /// `key`'s latest reply. A session this device holds little of replays its journal from
    /// the start, its latest message last: until it has, the latest events are asked for.
    private func reply(_ key: SessionKey, of fleet: Fleet) async -> WatchReply {
        let reply = WatchView.reply(fleet.session(fleet.source(for: key)), key: key)
        guard reply.text.isEmpty else { return reply }
        let asked = await WatchAnswers.within(WatchAnswers.patience) { () -> WatchReply? in
            let command = CommandBody.getLatestEvents(sessionId: key.sessionId)
            guard case .latestEvents(let events)? = try? await fleet.client.send(hostId: key.hostId, command: command)
            else { return nil }
            var model = SessionModel(key: key)
            model.apply(SessionUpdate(events: events, streaming: []))
            return WatchView.reply(model, key: key)
        }
        guard var latest = asked.flatMap({ $0 }) else { return reply }
        latest.state = reply.state
        latest.title = reply.title.isEmpty ? latest.title : reply.title
        return latest
    }

    /// Pushes what the watch shows each time it changes, until it shows something else.
    private func followShown() {
        pushes?.cancel()
        pushes = nil
        guard let fleet, shown != .closed else { return }
        let shown = shown
        pushes = Task { [weak self] in
            // The first is what the watch was just answered.
            var last: WatchMessage?
            await Self.follow({ Self.message(shown, of: fleet) }, every: Self.pushEvery) { message in
                if let last, message != last { self?.push(message) }
                last = message
            }
        }
    }

    /// Hands `body` what `read` returns now, and again each time what it read changes, at most
    /// once `every`, until the task is cancelled. Not `Observations`: its closure, isolated and
    /// typed-throwing, crashes Xcode 26.6's compiler as it emits the thunk for it.
    private static func follow<T>(_ read: () -> T, every: Duration, _ body: (T) -> Void) async {
        while !Task.isCancelled {
            let (changed, signal) = AsyncStream.makeStream(of: Void.self, bufferingPolicy: .bufferingNewest(1))
            let value = withObservationTracking(read) {
                signal.yield()
                signal.finish()
            }
            body(value)
            try? await Task.sleep(for: every)
            // A change during the wait is already in the stream.
            for await _ in changed { break }
        }
    }

    private static func message(_ shown: Shown, of fleet: Fleet) -> WatchMessage {
        switch shown {
        case .closed, .list: .sessions(WatchView.sessions(fleet.lists.all))
        case .session(let key): .reply(WatchView.reply(fleet.session(fleet.source(for: key)), key: key))
        }
    }

    private func push(_ message: WatchMessage) {
        let session = WCSession.default
        guard session.activationState == .activated, session.isReachable else {
            shown = .closed
            return
        }
        guard let data = try? WatchCoding.encode(message) else { return }
        session.sendMessageData(data, replyHandler: nil, errorHandler: nil)
    }
}

/// WatchConnectivity's reply handler, which may be called from any thread.
private struct ReplyHandler: @unchecked Sendable {
    let send: (Data) -> Void
}

extension WatchBridge: WCSessionDelegate {
    nonisolated func session(
        _ session: WCSession, activationDidCompleteWith activationState: WCSessionActivationState, error: (any Error)?
    ) {}

    nonisolated func sessionDidBecomeInactive(_ session: WCSession) {}

    /// The person switched to another watch: talk to that one.
    nonisolated func sessionDidDeactivate(_ session: WCSession) {
        session.activate()
    }

    nonisolated func sessionReachabilityDidChange(_ session: WCSession) {
        guard !session.isReachable else { return }
        Task { @MainActor in self.shown = .closed }
    }

    nonisolated func session(
        _ session: WCSession, didReceiveMessageData messageData: Data, replyHandler: @escaping (Data) -> Void
    ) {
        let reply = ReplyHandler(send: replyHandler)
        Task { @MainActor in
            var message = WatchMessage.failed("The iPhone app could not read this; update it.")
            if let request = try? WatchCoding.decode(WatchRequest.self, from: messageData) {
                message = await self.answer(request)
            }
            reply.send((try? WatchCoding.encode(message)) ?? Data())
        }
    }
}
#endif
