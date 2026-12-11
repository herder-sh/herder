import Foundation
import Herder
import Network
import Observation

/// Running agents on this Mac (Welcome's Run agents here, P28.19). The app is sandboxed and
/// can't install herder's background service, so Terminal does: `herder service install` there
/// opens the daemon's `herder://own` link in the app, which Welcome hands to `take`. The app
/// starts signing in to that daemon at `127.0.0.1`, pinned to the link's fingerprint, so only a
/// link of the daemon on this Mac goes any further, and gets the code its login waits with.
/// Then it asks your iPhone nearby (`NearbyJoin`, as a machine): your iPhone claims the daemon
/// and, with the same Face ID, lets this app's login in. The machine is saved as you, on this
/// Mac's daemon only, and Welcome ends.
///
/// Until a link comes, it checks every two seconds whether herder answers on its port here, to
/// say so.
@MainActor @Observable
final class RunHere {
    enum State: Equatable {
        /// No link yet; `running` once herder answers on this Mac.
        case waiting(running: Bool)
        /// Reaching this Mac's herder at the link's fingerprint.
        case checking
        /// Waiting for your iPhone to approve, over `nearby`.
        case asking
        /// Signing in failed: why.
        case failed(String)
    }

    /// Whether herder answers on this Mac.
    typealias Probe = @Sendable () async -> Bool
    /// Signs this app in to the daemon of a link at `hosts` once a device of yours approves the
    /// code passed to `shown`; throws when it can't.
    typealias LogIn = @MainActor (_ hosts: [String], _ fingerprint: String,
                                  _ shown: @escaping @MainActor (String) -> Void) async throws -> Void
    /// Asks a device of yours nearby to approve `claim`.
    typealias Ask = @MainActor (NearbyClaim) -> NearbyJoin

    private(set) var state = State.waiting(running: false)
    /// Asking your iPhone, once the login's code came.
    private(set) var nearby: NearbyJoin?
    private let probe: Probe
    private let ask: Ask
    /// The link being taken, so the same link is not taken twice, and how, to try again.
    @ObservationIgnored private var taking: ApprovalRequest?
    @ObservationIgnored private var logIn: LogIn?

    init(probe: @escaping Probe = { await RunHere.listening() }, ask: @escaping Ask = RunHere.multipeer) {
        self.probe = probe
        self.ask = ask
    }

    /// Checks whether herder answers here, until the task is cancelled; nothing once a link came.
    func watch() async {
        while !Task.isCancelled {
            await check()
            try? await Task.sleep(for: .seconds(2))
        }
    }

    /// Checks once whether herder answers here, while no link came yet.
    func check() async {
        guard case .waiting = state else { return }
        let running = await probe()
        if case .waiting = state { state = .waiting(running: running) }
    }

    /// Takes this Mac's own link: signs in to its daemon at `127.0.0.1`, and once it gives a
    /// code, asks your iPhone nearby to approve. Returns once signed in, or failed.
    func take(_ request: ApprovalRequest, logIn: @escaping LogIn) async {
        guard taking != request || state.retries else { return }
        stop()
        taking = request
        self.logIn = logIn
        state = .checking
        do {
            try await logIn(Self.loopback(request.hosts), request.fingerprint) { [weak self] code in
                guard let self, self.taking == request else { return }
                let join = self.ask(NearbyClaim(request, login: code))
                self.nearby = join
                join.start()
                self.state = .asking
            }
            nearby?.stop()
        } catch where Task.isCancelled || error is CancellationError {
            // Back, or Welcome gone: nothing to say.
            stop()
        } catch {
            let reached = state == .asking
            stop()
            taking = request
            state = .failed(reached ? describe(error)
                : "herder on this Mac didn’t answer for that link (\(describe(error))). Use the link Terminal shows on this Mac.")
        }
    }

    /// Takes the link that failed again: Try Again.
    func retry() async {
        guard state.retries, let taking, let logIn else { return }
        await take(taking, logIn: logIn)
    }

    /// Stops asking, and waits for a link again.
    func stop() {
        nearby?.stop()
        nearby = nil
        taking = nil
        state = .waiting(running: false)
    }

    /// This Mac's herder at the port of `hosts`, the link's addresses: only the daemon on this
    /// Mac answers there.
    nonisolated static func loopback(_ hosts: [String]) -> [String] {
        let port = hosts.first.flatMap { $0.split(separator: ":").last.flatMap { UInt16($0) } } ?? 7447
        return ["127.0.0.1:\(port)"]
    }

    /// Whether something listens on herder's port on this Mac, within a second.
    nonisolated static func listening(port: UInt16 = 7447) async -> Bool {
        let connection = NWConnection(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port) ?? .any, using: .tcp)
        let answer = Answer()
        return await withCheckedContinuation { continuation in
            let finish: @Sendable (Bool) -> Void = { listening in
                if answer.once() {
                    connection.cancel()
                    continuation.resume(returning: listening)
                }
            }
            connection.stateUpdateHandler = { state in
                switch state {
                case .ready: finish(true)
                case .failed, .waiting, .cancelled: finish(false)
                default: break
                }
            }
            connection.start(queue: .global(qos: .utility))
            DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + 1) { finish(false) }
        }
    }

    /// Asks over Multipeer Connectivity, as Welcome's nearby step does.
    static let multipeer: Ask = { claim in
        let name = MultipeerTransport.deviceName
        return NearbyJoin(transport: MultipeerTransport(.search, name: name), name: name, claim: claim) { _ in }
    }
}

/// Lets only the first of several callers through.
private final class Answer: @unchecked Sendable {
    private let lock = NSLock()
    private var done = false

    func once() -> Bool {
        lock.withLock {
            defer { done = true }
            return !done
        }
    }
}

extension RunHere.State {
    /// Whether taking the same link again helps.
    var retries: Bool {
        if case .failed = self { true } else { false }
    }
}

extension Fleet {
    /// Signs this app in to the daemon at `hosts` without a passkey, once a device of yours
    /// approves the code passed to `shown`; the machine is saved.
    func logIn(hosts: [String], fingerprint: String, shown: @escaping @MainActor (String) -> Void) async throws {
        _ = try await client.logIn(machine: FleetMachine(hosts: hosts, fingerprint: fingerprint), shown: LoginCode(shown))
    }
}

/// The app's `LoginShown`: hands the code to the main actor.
private final class LoginCode: LoginShown, @unchecked Sendable {
    private let hand: @MainActor (String) -> Void

    init(_ hand: @escaping @MainActor (String) -> Void) {
        self.hand = hand
    }

    func shown(code: String) {
        let hand = hand
        Task { @MainActor in hand(code) }
    }
}
