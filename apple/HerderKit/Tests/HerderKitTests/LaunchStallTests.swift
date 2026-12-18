import Foundation
import Herder
@testable import HerderKit
import Testing

/// A launch while the machines do not answer: the profile opened again after its daemon has
/// gone, the fleet following, and the main thread watched for the longest it goes without
/// turning. Prints `herder-cost launch-unreachable` lines.
@MainActor
@Suite(.serialized)
struct LaunchStallTests {
    @Test(.enabled(if: FakeDaemon.path != nil, "needs HERDER_FAKE_DAEMON"))
    func aLaunchWithTheMachinesGone() async throws {
        let directory = temporaryProfile()
        defer { try? FileManager.default.removeItem(at: directory) }
        do {
            guard case .opened(let fleet) = Profile.open(at: directory, client: "test") else {
                throw CancellationError()
            }
            let daemon = try FakeDaemon()
            try await fleet.signIn(to: daemon)
            let following = Task { await fleet.follow() }
            #expect(await eventually(within: 30) { fleet.machines.first?.connection == .connected })
            following.cancel()
            fleet.suspend()
            _ = daemon
        }
        try await Task.sleep(for: .seconds(1))
        guard case .opened(let fleet) = Profile.open(at: directory, client: "test") else {
            Issue.record("the profile did not open again")
            return
        }
        let following = Task { await fleet.follow() }
        defer { following.cancel() }
        let start = ContinuousClock.now
        var tick = start
        var stalls: [(at: Duration, length: Duration)] = []
        let seconds = Int(ProcessInfo.processInfo.environment["HERDER_LAUNCH_SECONDS"] ?? "") ?? 30
        while ContinuousClock.now - start < .seconds(seconds) {
            try await Task.sleep(for: .milliseconds(5))
            let now = ContinuousClock.now
            if now - tick > .milliseconds(100) { stalls.append((tick - start, now - tick)) }
            tick = now
        }
        let longest = stalls.map(\.length).max() ?? .zero
        print("herder-cost launch-unreachable stalls=\(stalls.count) longest ms=\(Int(longest / .milliseconds(1))) "
              + "at=\(stalls.map { "\(Int($0.at / .milliseconds(1)))+\(Int($0.length / .milliseconds(1)))" })")
    }
}
