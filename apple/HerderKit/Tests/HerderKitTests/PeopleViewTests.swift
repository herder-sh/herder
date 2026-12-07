import Foundation
import Herder
@testable import HerderKit
import Testing

/// What the People list and a teammate's sheet say: lines that tell namesakes apart, and
/// removals that name who goes and from where.
@MainActor struct PeopleViewTests {
    private let now = Timestamp.date("2026-10-29T12:00:00Z")!

    @Test func rowsSayDevicesUnlessTheRoleDiffersPerMachine() {
        let directory = Directory.demo(now: now)
        #expect(PeopleView.subtitle(directory, directory.teammates[0]) == "No devices yet")
        #expect(PeopleView.subtitle(directory, directory.me) == "3 devices")
        #expect(PeopleView.subtitle(directory, directory.teammates[1]) == directory.scope(directory.teammates[1]))
    }

    @Test func removingATeammateNamesThemAndEveryMachineTheSheetCovers() {
        let directory = Directory.demo(now: now)
        let kim = directory.teammates[1]
        let sheet = PersonSheet(directory: directory, person: kim, setRole: { _, _ in }, signOut: { _ in }, itsMe: {})
        let removal = sheet.removal(directory.devices(of: kim))
        #expect(removal.identity == "Kim")
        #expect(removal.scope == .allMachines)
        #expect(removal.confirmTitle == "Remove from all your machines")
        #expect(removal.detail.isEmpty, "no one else is called Kim")
        #expect(removal.needsTyping, "a removal from every machine asks for the name")
        #expect(removal.consequences == ["Kim loses access to all your machines.",
                                         "Their 2 devices are signed out of all your machines."])
    }

    @Test func removingFromAMachinesPageReachesOnlyThatMachine() {
        let directory = Directory.demo(now: now).only("trash")
        let sam = directory.teammates[0]
        let sheet = PersonSheet(directory: directory, person: sam, setRole: { _, _ in }, signOut: { _ in }, itsMe: {})
        let removal = sheet.removal([])
        #expect(removal.scope == .machine("trash-can-01"))
        #expect(!removal.needsTyping)
    }

    @Test func signingOutADeviceNamesWhoseItIsAndItsMachines() throws {
        let directory = Directory.demo(now: now)
        let kim = directory.teammates[1]
        let sheet = PersonSheet(directory: directory, person: kim, setRole: { _, _ in }, signOut: { _ in }, itsMe: {})
        let phone = try #require(directory.devices(of: kim).first)
        let signOut = sheet.signOutConfirmation(phone)
        #expect(signOut.identity == "Kim’s iPhone")
        #expect(signOut.scope == .machine("this Mac, trash-can-01 and draugelis"))
        #expect(signOut.confirmTitle == "Sign out of this Mac, trash-can-01 and draugelis")
        #expect(signOut.detail.isEmpty, "Kim has one iPhone")
    }

    @Test func theActsForBannerNamesNoUserId() {
        #expect(!ActsForBanner.message("devbox").contains("u-"))
        #expect(ActsForBanner.message("devbox").contains("devbox"))
    }

    @Test func namesakesGetASecondLineThatTellsThemApart() {
        var directory = Directory.demo(now: now)
        directory.teammates.append(Directory.Person(id: "sam-2", name: "Sam", roles: ["mac": .owner, "trash": .owner,
                                                                                     "draugelis": .owner, "hub-0": .owner,
                                                                                     "draugelis-hub": .owner]))
        #expect(PersonSheet.namesake(directory, directory.teammates[0]) == "Member on all your machines")
        #expect(PersonSheet.namesake(directory, directory.teammates[2]) == "Owner on all your machines")
        let phones = [Directory.Device(id: "p1", kind: .phone, lastSeen: now, paired: ["mac": ["a"]]),
                      Directory.Device(id: "p2", kind: .phone, lastSeen: now, paired: ["mac": ["b"], "trash": ["c"]])]
        #expect(PersonSheet.namesake(phones[1], among: phones, now: now) == "On 2 machines, seen today")
        #expect(PersonSheet.namesake(phones[1], among: [phones[1]], now: now).isEmpty)
    }
}
