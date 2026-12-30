import Foundation
import Herder
@testable import HerderKit
import Testing

/// Add › Your iPhone or iPad: how long its QR code works, and how the step knows the new phone
/// signed in.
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

    /// The first hub pass to run out is when the QR code stops reaching the hub; a link
    /// without one shows no time.
    @Test func theCodeLastsUntilTheFirstHubPassRunsOut() throws {
        #expect(AddPhone.expiresAt(Self.link([Self.machine(1), Self.machine(2)])) == nil)
        var bare = Self.machine(3)
        bare.pass = SignInPass(wireguard: nil, relay: nil)
        #expect(AddPhone.expiresAt(Self.link([bare])) == nil)

        let link = Self.link([Self.machine(1, relayExpires: "2096-10-02T07:20:00Z"), Self.machine(2),
                              Self.machine(3, relayExpires: "2096-10-02T07:15:00Z")])
        let expiresAt = try #require(AddPhone.expiresAt(link))
        #expect(expiresAt == Timestamp.date("2096-10-02T07:15:00Z"))
    }

    @Test func theCodeSaysHowLongItWorksThenToOpenItAgain() {
        let expiresAt = Date(timeIntervalSince1970: 1_000_000)
        #expect(AddPhone.lasts(expiresAt, now: expiresAt - 872)
            == "Works for the next 15 minutes. Your phone still asks for your passkey.")
        #expect(AddPhone.lasts(expiresAt, now: expiresAt - 30)
            == "Works for the next minute. Your phone still asks for your passkey.")
        #expect(AddPhone.lasts(expiresAt, now: expiresAt)
            == "This code no longer reaches your hub. Go back and open it again for a new one.")
        #expect(AddPhone.lasts(nil, now: expiresAt) == "Your phone still asks for your passkey.")
    }

    /// The phone step ends on the first device, not a terminal, that wasn't among yours when
    /// it opened.
    @Test func theNewPhoneIsTheDeviceThatWasNotThereBefore() {
        let devices = [
            Directory.Device(id: "mac", kind: .mac, current: true),
            Directory.Device(id: "term", kind: .terminal, host: "build-box"),
            Directory.Device(id: "phone", kind: .phone, name: "iPhone 16 Pro"),
        ]
        #expect(AddPhone.joined(devices, known: ["mac", "phone"]) == nil)
        #expect(AddPhone.joined(devices, known: ["mac"]) == "iPhone 16 Pro")
        #expect(AddPhone.joined(Array(devices.prefix(2)), known: ["mac"]) == nil, "a terminal is not the phone")
    }

    @Test func signedInSaysTheHubAndItsMachines() {
        #expect(signedInLine(hub: "home-hub", machines: 3) == "Signed in to home-hub and its 3 machines")
        #expect(signedInLine(hub: "home-hub", machines: 1) == "Signed in to home-hub and its 1 machine")
        #expect(signedInLine(hub: "home-hub", machines: 0) == "Signed in to home-hub")
        #expect(signedInLine(hub: nil, machines: 2) == "Signed in to your 2 machines")
    }

    /// A nearby device found or asking shows over the link; while it only looks, under it.
    @Test func aNearbyDeviceShowsOverTheLinkOnceFound() {
        #expect(!NearbyApproval.State.listening.says)
        #expect(!NearbyApproval.State.off.says)
        #expect(NearbyApproval.State.connecting("Studio Mac").says)
        #expect(NearbyApproval.State.dropped("Studio Mac").says)
    }
}
