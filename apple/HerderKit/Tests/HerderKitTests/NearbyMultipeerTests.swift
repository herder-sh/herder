#if os(macOS)
import Foundation
import Herder
@testable import HerderKit
import Testing

/// Setting up a device nearby over real Multipeer Connectivity, both sides in this one process:
/// a device of yours listening and a new device searching find each other, connect, and complete
/// hello, reply, reveal and the link. On a service type of the test's own, so it never meets a
/// real device of yours on the same network, nor another run of this test.
@MainActor struct NearbyMultipeerTests {
    /// The links the new device got.
    @MainActor final class Joined {
        var links: [FleetLink] = []
    }

    /// A transport that passes everything through, noting each event, so a failure says how far
    /// Multipeer got: found, connected, received, lost or failed.
    final class Spy: NearbyTransport, @unchecked Sendable {
        let inner: NearbyTransport
        @MainActor private(set) var seen: [String] = []

        init(_ inner: NearbyTransport) { self.inner = inner }

        func start(_ events: @escaping @MainActor @Sendable (NearbyEvent) -> Void) {
            inner.start { [self] event in
                switch event {
                case .found: seen.append("found")
                case .connected: seen.append("connected")
                case .received(let data, _): seen.append("received \(NearbyMessage(data)?.kind ?? "?")")
                case .lost: seen.append("lost")
                case .failed(let why): seen.append("failed: \(why)")
                }
                events(event)
            }
        }

        func send(_ data: Data, to peer: NearbyPeer) { inner.send(data, to: peer) }
        func stop() { inner.stop() }
    }

    @Test(.timeLimit(.minutes(1)))
    func aDeviceOfYoursAndANewOneCompleteTheHandshakeOverMultipeer() async throws {
        // Bonjour service types: at most 15 lowercase letters, digits and hyphens.
        let service = "hn-" + String(UUID().uuidString.lowercased().filter(\.isHexDigit).prefix(10))
        let listen = Spy(MultipeerTransport(.listen, name: "herder test iPhone", service: service))
        let search = Spy(MultipeerTransport(.search, name: "herder test Mac", service: service))
        let joined = Joined()
        let approval = NearbyApproval(transport: listen, confirm: {}, share: { fleetLinkToString(link: NearbyTests.link) }, claim: { _ in })
        let join = NearbyJoin(transport: search, name: "herder test Mac") { joined.links.append($0) }
        approval.start()
        join.start()
        defer {
            approval.stop()
            join.stop()
        }

        try await until("the request reaches the device of yours", seconds: 40, states: approval, join, listen, search) { approval.request != nil }
        let request = try #require(approval.request)
        #expect(request.name == "herder test Mac")
        #expect(join.state == .matching(name: "herder test iPhone", code: request.code), "both screens show the same code")

        await approval.approve()
        #expect(approval.state == .sent("herder test Mac"))
        try await until("the link reaches the new device", seconds: 15, states: approval, join, listen, search) { !joined.links.isEmpty }
        #expect(join.state == .joined("herder test iPhone"))
        #expect(joined.links.map { $0.machines.map(\.name) } == [["devbox"]])
    }

    /// Waits for `done`, failing with both sides' states after `seconds`.
    private func until(_ what: String, seconds: Double, states approval: NearbyApproval, _ join: NearbyJoin,
                       _ listen: Spy, _ search: Spy, _ done: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(seconds)
        while !done() {
            guard Date() < deadline else {
                Issue.record("""
                    \(what) not within \(Int(seconds)) s: approval \(approval.state.kind), join \(join.state.kind); \
                    the device of yours heard \(listen.seen), the new one \(search.seen)
                    """)
                throw CancellationError()
            }
            try await Task.sleep(for: .milliseconds(100))
        }
    }
}
#endif
