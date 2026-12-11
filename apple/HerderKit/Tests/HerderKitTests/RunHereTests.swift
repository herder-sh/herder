import Foundation
import Herder
@testable import HerderKit
import Testing

/// Running agents on this Mac, with a fake port check, a fake login and fake transports.
@MainActor struct RunHereTests {
    static let request = ApprovalRequest(kind: .machine, name: "studio", code: "K7Q-4PD",
                                         fingerprint: String(repeating: "cd", count: 32),
                                         hosts: ["192.168.1.30:7448", "[fd00::1]:7448"])

    /// Answers the port check from a list, one answer per check.
    final class Answers: @unchecked Sendable {
        private let lock = NSLock()
        private var answers: [Bool]
        init(_ answers: [Bool]) { self.answers = answers }
        func next() -> Bool { lock.withLock { answers.isEmpty ? false : answers.removeFirst() } }
    }

    /// What the fakes saw.
    @MainActor final class Seen {
        var claimed: [NearbyClaim] = []
        var tries = 0
    }

    @Test func itSaysOnceHerderRunsOnThisMac() async {
        let answers = Answers([false, true])
        let here = RunHere(probe: { answers.next() }, ask: { _ in fatalError("no link yet") })
        await here.check()
        #expect(here.state == .waiting(running: false))
        await here.check()
        #expect(here.state == .waiting(running: true))
    }

    @Test func onlyThisMacsHerderIsAsked() {
        #expect(RunHere.loopback(Self.request.hosts) == ["127.0.0.1:7448"])
        #expect(RunHere.loopback([]) == ["127.0.0.1:7447"])
    }

    /// The link's daemon gives a login code; the Mac asks your iPhone nearby with its claim and
    /// that code, and your iPhone's one approval claims it and lets the login in.
    @Test func theLoginsCodeGoesToYourIPhoneWithTheClaim() async throws {
        let air = FakeAir(), clock = FakeClock()
        let phone = air.transport("Tomas’s iPhone"), mac = air.transport("Studio Mac")
        let seen = Seen()
        let approval = NearbyApproval(transport: phone, confirm: {}, share: { "" }, claim: { seen.claimed.append($0) },
                                      after: clock.after)
        approval.start()
        let here = RunHere(probe: { true }, ask: { claim in
            NearbyJoin(transport: mac, name: "Studio Mac", claim: claim, after: clock.after) { _ in }
        })
        let approved = AsyncStream<Void>.makeStream()
        let taking = Task {
            await here.take(Self.request) { hosts, fingerprint, shown in
                #expect(fingerprint == Self.request.fingerprint)
                seen.asked.append(hosts)
                shown("ABC-DEF")
                for await _ in approved.stream { return }
            }
        }
        while here.state != .asking { await Task.yield() }
        #expect(seen.asked == [["127.0.0.1:7448"]])
        air.connect(phone, mac)
        air.flush()
        let request = try #require(approval.request)
        #expect(request.machine == NearbyClaim(Self.request, login: "ABC-DEF"))
        #expect(here.nearby?.state == .matching(name: "Tomas’s iPhone", code: request.code))
        #expect(seen.claimed.isEmpty)
        await approval.approve()
        #expect(seen.claimed.map(\.login) == ["ABC-DEF"] && seen.claimed.first?.request == Self.request)
        approved.continuation.finish()
        await taking.value
        #expect(mac.stops >= 1, "the Mac stops asking once it is signed in")
    }

    @Test func aLinkOfAnotherMachineSaysSoAndTriesAgain() async {
        let here = RunHere(probe: { true }, ask: { _ in fatalError("never asks") })
        let seen = Seen()
        await here.take(Self.request) { _, _, _ in
            seen.tries += 1
            throw HerderError.Unreachable(detail: "no address answered")
        }
        guard case .failed(let why) = here.state else {
            Issue.record("not failed: \(here.state)")
            return
        }
        #expect(why.contains("didn’t answer for that link"))
        await here.retry()
        #expect(seen.tries == 2)
    }
}
