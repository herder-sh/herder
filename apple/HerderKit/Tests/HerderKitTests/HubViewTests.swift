import Foundation
import Herder
@testable import HerderKit
import Testing

@MainActor
struct SetupTests {
    private let now = Timestamp.date("2026-10-29T12:00:00Z")!

    /// `sampleFleetMachines` with draugelis offline, and work-mbp a herder ahead of trash-can-01.
    private func machines() -> [Machine] {
        var machines = sampleFleetMachines(now: now)
        machines[0].herderVersion = "0.21.0"
        machines[1].herderVersion = "0.20.0"
        machines[2].connection = .disconnected(error: "connection refused")
        return machines
    }

    private func overview(_ machines: [Machine]) -> ProvidersOverview {
        ProvidersOverview(accounts: ProviderAccounts(machines: machines, now: now),
                          versions: ProviderVersions(machines: machines), installs: [:])
    }

    @Test func problemsComeFirstEachWithItsFixThenSuggestions() {
        let machines = machines()
        let found = HubProblem.found(machines: machines, overview: overview(machines), unclaimed: true, directory: nil)
        #expect(found.map(\.id) == ["claim", "signed-out.h-can/ops", "herder-update", "cli-updates"])
        #expect(found.map(\.suggestion) == [false, false, true, true])
        #expect(found[1].title == "Claude · ops is signed out")
        #expect(found[1].detail == "Sessions on trash-can-01 can’t use this login until someone signs in again.")
        #expect(found[2].title == "herder 0.21.0 is out" && found[2].detail == "trash-can-01 runs 0.20.0.")
        #expect(found[2].fix == .updateHerder(["h-can"]) && found[2].action == "Update")
        #expect(found[3].title == "Claude and Codex have updates" && found[3].detail == "On trash-can-01.")
        // Only the problems need you; an update never does.
        #expect(found.needingYou.map(\.id) == ["claim", "signed-out.h-can/ops"])
        #expect(found.updates.map(\.id) == ["herder-update", "cli-updates"])
        #expect(HubProblem.status(found) == "2 need you")
        // Nothing in the UI says "claim".
        #expect(found.allSatisfy { !"\($0.title) \($0.detail) \($0.action)".lowercased().contains("claim") })
    }

    /// A laptop asleep or away is expected: an offline machine never needs you.
    @Test func anOfflineMachineNeedsNothing() {
        var machines = sampleFleetMachines(now: now)
        machines[1].accounts = machines[1].accounts.map { var account = $0; account.needsLogin = nil; return account }
        machines[1].providers = machines[0].providers
        for index in machines.indices {
            machines[index].connection = .disconnected(error: "192.168.1.147:7447: no answer in 10s")
        }
        let found = HubProblem.found(machines: machines, overview: overview(machines), unclaimed: false, directory: nil)
        #expect(found.isEmpty)
    }

    @Test func nothingNeedsYouWhenAllIsWell() {
        var machines = sampleFleetMachines(now: now)
        machines[1].accounts = machines[1].accounts.map { var account = $0; account.needsLogin = nil; return account }
        machines[1].providers = machines[0].providers
        let found = HubProblem.found(machines: machines, overview: overview(machines), unclaimed: false, directory: nil)
        #expect(found.isEmpty)
        #expect(HubProblem.status(found) == "Everything is set up")
    }

    /// An update stops nothing, so it is not in the badge's count or the header's line.
    @Test func anUpdateNeverNeedsYou() {
        var machines = sampleFleetMachines(now: now)
        machines[1].accounts = machines[1].accounts.map { var account = $0; account.needsLogin = nil; return account }
        machines[0].herderVersion = "0.21.0"
        machines[1].herderVersion = "0.20.0"
        let found = HubProblem.found(machines: machines, overview: overview(machines), unclaimed: false, directory: nil)
        #expect(found.map(\.id) == ["herder-update", "cli-updates"])
        #expect(found.needingYou.isEmpty)
        #expect(HubProblem.status(found) == "Everything is set up")
    }

    /// Machines claimed before a claim linked them to your hub: Link puts those whose herder
    /// takes it on the hub; an older one is updated first.
    @Test func machinesNotOnYourHubAreLinkedOrUpdatedFirst() {
        var machines = sampleFleetMachines(now: now)
        machines[0].herderVersion = "0.29.5"
        machines[1].herderVersion = "0.29.4"
        let linking = HubProblem.linkToHub([machines[0], machines[1]])
        #expect(linking?.title == "2 machines aren’t on your hub")
        #expect(linking?.detail == "Your other devices don’t get them on their own. Update herder on \(machines[1].name) first.")
        #expect(linking?.action == "Link" && linking?.fix == .linkToHub([machines[0].hostId]))
        let old = HubProblem.linkToHub([machines[1]])
        #expect(old?.title == "1 machine isn’t on your hub")
        #expect(old?.fix == .updateHerder([machines[1].hostId]) && old?.action == "Update")
        // Two to update first: the count in brackets, as Providers' Update All (3) writes it.
        machines[0].herderVersion = "0.29.4"
        #expect(HubProblem.linkToHub([machines[0], machines[1]])?.action == "Update all (2)")
        #expect(HubProblem.linkToHub([]) == nil)
        // It needs you.
        let found = HubProblem.found(machines: [], overview: overview([]), unclaimed: false, directory: nil,
                                     notOnHub: [machines[0]])
        #expect(found.needingYou.map(\.id) == ["not-on-hub"])
    }

    /// Hub's one Add asks what you are adding, in plain words: a phone, a web browser or a
    /// computer to run agents; this Mac only where it can be added.
    @Test func addAsksWhatYouAreAdding() {
        #expect(AddChoice.allCases.map { $0.title(touch: false) }
            == ["Your iPhone or iPad", "A web browser", "A computer to run agents"])
        #expect(AddChoice.phone.title(touch: true) == "Another iPhone or iPad")
        #expect(AddChoice.phone.subtitle(thisMac: true) == "Use herder on your phone")
        #expect(AddChoice.browser.subtitle(thisMac: false) == "Use herder at app.herder.sh on any computer")
        #expect(AddChoice.computer.subtitle(thisMac: false) == "A Mac or Linux computer")
        #expect(AddChoice.computer.subtitle(thisMac: true) == "A Mac or Linux computer, or this Mac")
        #expect(AddChoice.allCases.filter(\.signsInAsYou) == [.phone, .browser])
    }

    /// Add opens on its choices, or on a step: Machines opens it on A computer to run agents.
    /// On any step it takes a claim link `herder service install` opens, as Add machine does,
    /// and turns to the computer step.
    @Test func addOpensOnItsChoicesOrOnAStep() {
        #expect(AppSheet.add() == .add(nil))
        #expect(AppSheet.takesClaims(.add(.computer)))
        #expect(AppSheet.takesClaims(.addMachine()))
        #expect(AppSheet.takesClaims(.add(.phone)))
        #expect(AppSheet.takesClaims(.add()))
        #expect(!AppSheet.takesClaims(nil))
    }

    @Test func aTeammatesDevicesAreTheirsAndNeverThisOne() async throws {
        let people = FleetPeople { hostId, _ in .people(people: FleetPeopleTests.people[hostId] ?? []) }
        let machines = [machine("devbox", name: "devbox", sessions: [], personId: "p-tomas"),
                        machine("laptop", name: "laptop", sessions: [], role: .member, personId: "p-tomas")]
        await people.reload(machines)
        let directory = try #require(people.directory(machines, localNames: []))
        let sam = try #require(directory.teammates.first { $0.name == "Sam" })
        // Sam's Mac runs this app's client too, but only yours can be this device.
        #expect(directory.devices(of: sam).map(\.title) == ["Mac"])
        #expect(directory.devices(of: sam)[0].paired == ["devbox": ["d2"]])
        #expect(directory.devices(of: sam)[0].reach == "On 1 machine")
        #expect(directory.devices(of: directory.me).map(\.title) == ["This Mac", "iPhone"])
    }

    @Test func aPersonsSheetSaysTheirRoleAndDevices() {
        let directory = Directory.demo(now: now)
        #expect(PersonSheet.summary(directory, directory.teammates[1]) == "Different per machine · 2 devices")
        #expect(PersonSheet.summary(directory, directory.teammates[0]) == "Member on all your machines")
    }
}
