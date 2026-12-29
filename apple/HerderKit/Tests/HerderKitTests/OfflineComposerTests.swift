import Foundation
import Herder
@testable import HerderKit
import Testing

/// A session whose host is out of reach stays drivable: what is typed waits for the host
/// instead of the composer locking.
@MainActor struct OfflineComposerTests {
    /// A hub listing h1's session `01A`, h1 offline as the hub sees it.
    private func hub() -> Machine {
        var hub = machine("hub", name: "hub", sessions: ["01A"], hosts: [
            FleetHost(hostId: "h1", hostName: "builder", online: false, lastSeen: "2026-01-01T00:00:00Z"),
        ])
        hub.sessions[0].hostId = "h1"
        return hub
    }

    private func fleet(_ machines: [Machine]) throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        fleet.setMachinesForTesting(machines)
        return fleet
    }

    @Test func aHubsCopyOfAPairedHostsSessionSendsToTheHostWhileItIsOutOfReach() throws {
        let fleet = try fleet([hub(), machine("h1", name: "builder", sessions: ["01A"],
                                              connection: .disconnected(error: "no answer in 10s"))])
        let copy = SessionKey(hostId: "hub", sessionId: "01A")
        #expect(fleet.origin(of: copy) == SessionKey(hostId: "h1", sessionId: "01A"))
        #expect(fleet.drivable(copy))
        #expect(!fleet.reachesHost(of: copy))
    }

    @Test func aHubsCopyOfAHostThisDeviceNeverPairedStaysReadOnly() throws {
        let fleet = try fleet([hub()])
        #expect(!fleet.drivable(SessionKey(hostId: "hub", sessionId: "01A")))
    }

    @Test func aSessionOnItsOwnHostIsDrivenThereConnectedOrNot() throws {
        let fleet = try fleet([machine("h1", name: "builder", sessions: ["01A"], connection: .disconnected(error: "gone"))])
        let key = SessionKey(hostId: "h1", sessionId: "01A")
        #expect(fleet.origin(of: key) == key)
        #expect(fleet.drivable(key))
        #expect(!fleet.reachesHost(of: key))
    }

    @Test func theComposerSaysWhatIsSentWaitsForAHostOutOfReach() {
        #expect(Fleet.away(machine: "builder", offline: false, reached: true) == nil)
        #expect(Fleet.away(machine: "builder", offline: true, reached: true)
            == "builder is out of reach · messages send once it’s back")
        #expect(Fleet.away(machine: nil, offline: false, reached: false)
            == "The host is out of reach · messages send once it’s back")
    }

    /// Out of reach, the screen says only that: the header says Offline over the wait for
    /// capacity the host said last, and the transcript drops the wait for the agent, keeping
    /// what was sent.
    @Test func aHostOutOfReachHidesWhatItSaidLast() {
        #expect(SessionHeading.saysOffline(state: .waiting, offline: true))
        #expect(SessionHeading.saysOffline(state: .running, offline: true))
        #expect(!SessionHeading.saysOffline(state: .waiting, offline: false))
        // A question still waits for the person; its answer goes once the host is back.
        #expect(!SessionHeading.saysOffline(state: .needsYou, offline: true))
        #expect(!SessionHeading.saysOffline(state: .archived, offline: true))

        let sent = Outgoing(text: "fix it")
        let blocks: [TranscriptBlock] = [.user(id: "u", text: "fix it", outgoing: sent),
                                         .working(since: nil, waiting: true)]
        #expect(SessionHeading.transcript(blocks, offline: false).count == 2)
        let shown = SessionHeading.transcript(blocks, offline: true)
        #expect(shown.count == 1)
        guard case .user = shown.first else { Issue.record("the message sent should stay"); return }
    }
}
