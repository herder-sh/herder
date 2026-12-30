import Foundation
import Herder
@testable import HerderKit
import Testing

/// Add › A device of yours: the step for each kind of device, what the link holds, and how
/// long its hub pass lasts.
struct AddDeviceTests {
    static func machine(_ n: Int, relayExpires: String? = nil) -> FleetMachine {
        var machine = FleetJoinTests.machine(n)
        if let relayExpires {
            machine.pass = SignInPass(wireguard: nil, relay: RelayGrant(url: "https://relay.example.workers.dev", token: "t",
                                                                        expiresAt: relayExpires))
        }
        return machine
    }

    static func link(_ machines: [FleetMachine]) -> FleetLink {
        FleetLink(person: FleetJoinTests.person, machines: machines)
    }

    @Test func eachKindOfDeviceHasItsOneStep() {
        #expect(NewDevice.allCases.map(\.title) == ["Phone", "Browser", "Computer"])
        #expect(NewDevice.phone.step == "Scan this code with the herder app on your phone.")
        #expect(NewDevice.browser.step == "Open \(WebApp.address) in the browser and paste this link.")
        #expect(WebApp.address == "app.herder.sh")
        #expect(NewDevice.computer.step == "Open herder there and choose Set up from my other device, or paste this link.")
        #expect(NewDevice.allCases.filter(\.scans) == [.phone])
    }

    @Test func theNoteSaysWhatTheLinkHolds() {
        #expect(AddDeviceContent.note(machines: 1)
            == "The link names your machine and how to reach it. It still asks for your passkey.")
        #expect(AddDeviceContent.note(machines: 5)
            == "The link names your 5 machines and how to reach them. Each one still asks for your passkey.")
    }

    /// A browser here is told it can't reach the hub only while this Mac reaches none of the
    /// link's addresses itself and its own herder, which would take it there, isn't running.
    @Test func aBrowserHereIsToldWhenNothingTakesItToTheHub() {
        #expect(AddDeviceContent.browserHere(reached: false, daemon: false)
            == "A browser here can’t reach your hub: start herder on this Mac first (This Mac › Run agents on this Mac), or open it on your home network.")
        #expect(AddDeviceContent.browserHere(reached: true, daemon: false) == nil)
        #expect(AddDeviceContent.browserHere(reached: false, daemon: true) == nil)
    }

    /// The first hub pass to run out is when the link stops reaching the hub; a link without
    /// one shows no expiry.
    @Test func theExpiryIsTheFirstHubPassToRunOut() throws {
        #expect(AddDeviceContent.expiresAt(Self.link([Self.machine(1), Self.machine(2)])) == nil)
        var bare = Self.machine(3)
        bare.pass = SignInPass(wireguard: nil, relay: nil)
        #expect(AddDeviceContent.expiresAt(Self.link([bare])) == nil)

        let link = Self.link([Self.machine(1, relayExpires: "2096-10-02T07:20:00Z"), Self.machine(2),
                              Self.machine(3, relayExpires: "2096-10-02T07:15:00Z")])
        let expiresAt = try #require(AddDeviceContent.expiresAt(link))
        #expect(expiresAt == Timestamp.date("2096-10-02T07:15:00Z"))
    }

    @Test func theExpiryCountsDownThenSaysToMakeANewLink() {
        let expiresAt = Date(timeIntervalSince1970: 1_000_000)
        #expect(AddDeviceContent.expiry(expiresAt, now: expiresAt - 872) == "Reaches your hub for 14:32")
        #expect(AddDeviceContent.expiry(expiresAt, now: expiresAt - 0.4) == "Reaches your hub for 0:01")
        #expect(AddDeviceContent.expiry(expiresAt, now: expiresAt) == "It no longer reaches your hub. Close this and open it again for a new link.")
        #expect(AddDeviceContent.expiry(expiresAt, now: expiresAt + 60) == "It no longer reaches your hub. Close this and open it again for a new link.")
    }

    /// A nearby device found or asking shows over the link; while it only looks, under it.
    @Test func aNearbyDeviceShowsOverTheLinkOnceFound() {
        #expect(!NearbyApproval.State.listening.says)
        #expect(!NearbyApproval.State.off.says)
        #expect(NearbyApproval.State.connecting("Studio Mac").says)
        #expect(NearbyApproval.State.dropped("Studio Mac").says)
    }
}
