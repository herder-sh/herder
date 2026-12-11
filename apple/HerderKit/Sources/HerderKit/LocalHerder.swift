import Foundation
import Herder
import Network

/// herder's daemon on the Mac this app runs on (P28.19): Add a machine's This Mac waits for it
/// to answer, and a machine approved from a link of its own is reached at 127.0.0.1.
enum LocalHerder {
    /// herder's port, unless its config says another.
    static let port: UInt16 = 7447

    /// Whether something answers on `port` of this device's loopback, within a second.
    nonisolated static func listening(port: UInt16 = LocalHerder.port) async -> Bool {
        let connection = NWConnection(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port) ?? .any, using: .tcp)
        let answer = Once()
        return await withCheckedContinuation { continuation in
            let finish: @Sendable (Bool) -> Void = { listening in
                guard answer.first() else { return }
                connection.cancel()
                continuation.resume(returning: listening)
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

    /// This device's loopback at the port of `hosts`, a `herder://own` link's addresses.
    nonisolated static func loopback(_ hosts: [String]) -> String {
        let port = hosts.first.flatMap { $0.split(separator: ":").last.flatMap { UInt16($0) } } ?? port
        return "127.0.0.1:\(port)"
    }
}

/// Lets only the first of several callers through.
private final class Once: @unchecked Sendable {
    private let lock = NSLock()
    private var done = false

    func first() -> Bool {
        lock.withLock {
            defer { done = true }
            return !done
        }
    }
}

extension Fleet {
    /// Where to reach the machine of `request`: on a Mac whose own herder it is, 127.0.0.1
    /// first, so it stays This Mac whatever network the Mac is on; else the link's addresses.
    /// Only the daemon whose certificate the link pins signs in at 127.0.0.1, so another
    /// machine's link never takes it.
    func reachable(_ request: ApprovalRequest) async -> [String] {
        #if os(macOS)
        let local = LocalHerder.loopback(request.hosts)
        guard !request.hosts.contains(local),
              (try? await client.signIn(hosts: [local], fingerprint: request.fingerprint, passkeys: [])) != nil
        else { return request.hosts }
        return [local] + request.hosts
        #else
        return request.hosts
        #endif
    }
}
