import Foundation
import Herder
import Observation
import WatchLink
#if os(iOS)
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
        didSet { if shown != oldValue { followShown() } }
    }
    private var pushes: Task<Void, Never>?
    private var waiting: Task<Void, Never>?
    /// How long a send or a fetch may take before the watch is answered without it: the watch
    /// gives up on an answer after ten seconds.
    static let patience = Duration.seconds(6)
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
            let snapshots = Observations { @MainActor in Self.snapshot(of: fleet) }
            var sent: WatchSnapshot?
            for await snapshot in snapshots {
                if let snapshot, snapshot.differs(from: sent), self?.transfer(snapshot, urgent: sent != nil) == true {
                    sent = snapshot
                }
                try? await Task.sleep(for: Self.transferEvery)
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
        if case .closed = request {
            shown = .closed
            return .ok
        }
        // In the background the client is suspended, and what the fleet holds may be old.
        guard let fleet, fleet.machines.contains(where: { $0.connection == .connected }) else { return .unavailable }
        switch request {
        case .sessions:
            shown = .list
            return .sessions(WatchView.sessions(fleet.lists.all))
        case .reply(let id):
            guard let key = WatchView.key(id) else { return .failed("This session is gone.") }
            shown = .session(key)
            return .reply(await reply(key, of: fleet))
        case .send(let id, let text):
            guard let key = WatchView.key(id), fleet.session(key) != nil else { return .failed("This session is gone.") }
            shown = .session(key)
            // Sent as the composer sends it: queued behind a running turn. A machine out of
            // reach gets it once connected; the watch hears it is on its way.
            let delivered: Void? = await Self.within(Self.patience) { await fleet.submit(text, to: key) }
            if delivered != nil, let refusal = fleet.refusals[key] { return .failed(refusal) }
            return .ok
        case .closed:
            return .ok
        }
    }

    /// `key`'s latest reply. A session this device holds little of replays its journal from
    /// the start, its latest message last: until it has, the latest events are asked for.
    private func reply(_ key: SessionKey, of fleet: Fleet) async -> WatchReply {
        let reply = WatchView.reply(fleet.session(fleet.source(for: key)), key: key)
        guard reply.text.isEmpty else { return reply }
        let asked = await Self.within(Self.patience) { () -> WatchReply? in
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

    /// What `operation` returns, or `nil` once `limit` has passed first; it runs on regardless.
    private static func within<T: Sendable>(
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
