import Foundation
import Herder
@testable import HerderKit
import Testing

/// Signing in to a fake daemon goes on while the main actor is busy: a machine refuses a
/// challenge left unanswered for 60 s, and CI's parallel run keeps the main actor busy longer
/// than that, which failed every test that signed in meanwhile.
@MainActor
struct FakeSignInTests {
    @Test(.enabled(if: FakeDaemon.path != nil, "needs HERDER_FAKE_DAEMON"))
    func aRecordedPasskeySignsInWhileTheMainActorIsBusy() async throws {
        let daemon = try FakeDaemon()
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("cannot open a fresh profile")
            return
        }
        let at = try parseFleetLink(link: daemon.link).machines[0]
        let passkey = try #require(RecordedPasskey(daemon.passkey))
        let client = fleet.client
        let done = DispatchSemaphore(value: 0)
        let signing = Task.detached {
            defer { done.signal() }
            return try await Fleet.signIn(client, hosts: at.hosts, fingerprint: at.fingerprint, with: passkey)
        }
        // Holds the main actor until the sign-in is done, as a long layout does.
        #expect(Self.blocks(until: done, seconds: 30))
        let hostId = try await signing.value
        #expect(client.machines().contains { $0.hostId == hostId })
    }

    /// Blocks the calling thread until `semaphore` is signalled; false after `seconds`.
    private static func blocks(until semaphore: DispatchSemaphore, seconds: Double) -> Bool {
        semaphore.wait(timeout: .now() + seconds) == .success
    }
}
