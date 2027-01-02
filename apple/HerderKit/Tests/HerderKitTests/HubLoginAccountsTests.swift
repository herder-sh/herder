import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Synchronization
import Testing
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// An account a host runs on one of its hub's logins: `vault-<pin>`, through the proxy.
func hubLoginAccount(_ pin: String, name: String, label: String, email: String? = nil, fallback: Bool = false,
                       session: Double? = nil, week: Double? = nil, now: Date = .now) -> Account {
    var usage: [UsageWindow] = []
    if let session {
        usage.append(UsageWindow(window: "five_hour", usedPercent: session,
                                 resetsAt: now.addingTimeInterval(3 * 3600 + 10 * 60).ISO8601Format()))
    }
    if let week {
        usage.append(UsageWindow(window: "seven_day", usedPercent: week,
                                 resetsAt: now.addingTimeInterval(4 * 86_400).ISO8601Format()))
    }
    return Account(accountId: "vault-\(pin)", provider: "claude", label: label,
                   configDir: "~/.herder/accounts/vault-\(pin)", email: email, usage: usage, fallback: fallback,
                   endpoint: "https://cpa.lan:8317", keySecret: AccountDraft.hubKeySecret, hubLogin: name)
}

/// Two hosts of the hub `h-hub`, each with its three logins as accounts and a login of its
/// own on the same email as one of them; the hub, owned unless `member`.
func hubLoginFleetMachines(member: Bool = false, now: Date = .now) -> [Machine] {
    let logins = [
        hubLoginAccount("work", name: "claude-ada@example.com.json", label: "Work", email: "ada@example.com",
                          session: 42, week: 81, now: now),
        hubLoginAccount("ops", name: "claude-ops@example.com.json", label: "ops@example.com", email: "ops@example.com",
                          session: 12, week: 30, now: now),
        hubLoginAccount("spare", name: "claude-spare.json", label: "Spare", fallback: true, now: now),
    ]
    let own = Account(accountId: "main", provider: "claude", label: "Main", configDir: nil, email: "ada@example.com",
                      usage: [UsageWindow(window: "five_hour", usedPercent: 5, resetsAt: nil)])
    let host = { (id: HostId) in FleetHost(hostId: id, hostName: id, online: true, lastSeen: now.ISO8601Format()) }
    return [
        machine("work-mbp", name: "work-mbp", sessions: [], accounts: [own] + logins, role: member ? .member : .owner),
        machine("trash-can-01", name: "trash-can-01", sessions: [], accounts: logins, role: member ? .member : .owner),
        machine("h-hub", name: "home-hub", sessions: [], hosts: [host("work-mbp"), host("trash-can-01")],
                role: member ? .member : .owner),
    ]
}

/// The logins of `hubLoginFleetMachines`' hub as it lists them: Ada's in `state`, Ops cooling
/// down for an hour, Spare in use. No machine reports any of them signed out.
func hubLoginFleetLogins(_ state: ProviderLoginState = .needsSignIn, now: Date = .now) -> [HostId: [ProviderLogin]] {
    ["h-hub": [
        ProviderLogin(name: "claude-ada@example.com.json", provider: "claude", label: "Work", email: "ada@example.com",
                      pin: "work", state: state, until: nil, message: "Refresh token expired"),
        ProviderLogin(name: "claude-ops@example.com.json", provider: "claude", label: "ops@example.com",
                      email: "ops@example.com", pin: "ops", state: .coolingDown,
                      until: now.addingTimeInterval(3600).ISO8601Format(), message: "quota exhausted"),
        ProviderLogin(name: "claude-spare.json", provider: "claude", label: "Spare", pin: "spare", state: .active,
                      until: nil, message: nil),
    ]]
}

/// A client whose hubs list `logins`; one left out answers with a failure.
final class LoginHubsClient: Client, @unchecked Sendable {
    @MainActor var logins: [HostId: [ProviderLogin]] = [:]
    /// Whether the hubs keep the app waiting, until `release`.
    @MainActor var holds = false
    /// The hubs that do even without it.
    @MainActor var slow: Set<HostId> = []
    @MainActor private(set) var waiting: [CheckedContinuation<Void, Never>] = []

    /// A fleet of `machines` whose hubs list `logins`, and its client.
    @MainActor static func fleet(_ machines: [Machine], logins: [HostId: [ProviderLogin]]) throws -> (Fleet, LoginHubsClient) {
        let opened = try Client.open(configDir: temporaryProfile().path, client: "test")
        let client = LoginHubsClient(unsafeFromHandle: opened.uniffiCloneHandle())
        client.logins = logins
        let fleet = Fleet(client: client)
        fleet.setMachinesForTesting(machines)
        return (fleet, client)
    }

    @MainActor func release() {
        for answer in waiting { answer.resume() }
        waiting = []
    }

    override func send(hostId: HostId, command: CommandBody) async throws -> CommandResult {
        guard case .listProviderLogins = command else { throw CancellationError() }
        return try await list(hostId)
    }

    @MainActor private func list(_ hub: HostId) async throws -> CommandResult {
        if holds || slow.contains(hub) { await withCheckedContinuation { waiting.append($0) } }
        guard let logins = logins[hub] else {
            throw HerderError.Rejected(info: ErrorInfo(code: .internal, message: "the proxy did not answer"))
        }
        return .providerLogins(logins: logins)
    }
}

/// What Providers and a hub login's page say of its state: what the hub reports, not what the
/// machines do.
@MainActor struct HubLoginStateTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func overview(_ logins: [HostId: [ProviderLogin]], machines: [Machine]? = nil) -> ProvidersOverview {
        let machines = machines ?? hubLoginFleetMachines(now: now)
        return ProvidersOverview(accounts: ProviderAccounts(machines: machines, hubLogins: logins, now: now),
                                 versions: ProviderVersions(machines: machines), installs: [:])
    }

    private func login(_ pin: String, in overview: ProvidersOverview) throws -> ProviderAccounts.Login {
        try #require(overview.accounts.groups.flatMap(\.logins).first { $0.account.accountId == "vault-\(pin)" })
    }

    @Test func aLoginOnlyTheHubKnowsIsSignedOutNeedsYou() throws {
        let overview = overview(hubLoginFleetLogins(now: now))
        let work = try login("work", in: overview)
        #expect(work.on.allSatisfy { $0.signedOut.isEmpty })
        #expect(ProviderAccountRow.state(work, now: now).text == "Signed out")
        #expect(ProviderAccountRow.state(work, now: now).tone == .danger)
        // Once, not once per machine.
        #expect(overview.signedOutOnHub.map(\.id) == [work.id] && overview.signedOut.isEmpty)
        #expect(overview.needsAttention && work.needsAttention)
        #expect(overview.status == "4 accounts · 1 needs sign-in")
        #expect(work.signedOutOnHubDetail == "Claude no longer accepts its sign-in. "
                + "Sessions on it fail on every machine on hub home-hub until you sign in again.")
        #expect(work.canSignInOnHub)
        // Its page says the same, beside its title and on each machine's row.
        #expect(AccountPage.chip(work, rows: [])?.text == "Signed out")
        #expect(work.hubState(short: true)?.text == "Signed out")
        // The machine's own login of that email is none of the hub's.
        let own = try #require(overview.accounts.groups.flatMap(\.logins).first { $0.account.accountId == "main" })
        #expect(own.hubState() == nil && ProviderAccountRow.state(own).text == "Ready")
    }

    @Test(arguments: [(ProviderLoginState.active, "Ready", "Hub · all machines"), (.error, "Failing", "Failing"),
                      (.disabled, "Turned off", "Turned off"), (.needsSignIn, "Signed out", "Signed out")])
    func eachStateReadsAsTheHubReportsIt(state: ProviderLoginState, text: String, chip: String) throws {
        let overview = overview(hubLoginFleetLogins(state, now: now))
        let work = try login("work", in: overview)
        #expect(ProviderAccountRow.state(work, now: now).text == text)
        #expect(work.hubState(short: true, now: now)?.text == text)
        #expect(AccountPage.chip(work, rows: [], now: now)?.text == chip)
        #expect(overview.signedOutOnHub.isEmpty == (state != .needsSignIn))
    }

    @Test func aLoginCoolingDownSaysUntilWhen() throws {
        let ops = try login("ops", in: overview(hubLoginFleetLogins(now: now)))
        let text = HubLogins.stateLabel(try #require(ops.listed), now: now)
        #expect(text.hasPrefix("Cooling down, back in 1"))
        #expect(ProviderAccountRow.state(ops, now: now).text == text)
        #expect(AccountPage.chip(ops, rows: [], now: now)?.text == text)
        #expect(ops.hubState(short: true, now: now)?.text == "Cooling down")
    }

    /// A hub tells its logins' states to its owners only: no one else reads "Ready".
    @Test func aStateTheHubDidNotTellIsNeverReady() throws {
        let machines = hubLoginFleetMachines(member: true, now: now)
        let work = try login("work", in: overview([:], machines: machines))
        #expect(ProviderAccountRow.state(work, now: now).text == "State unknown")
        #expect(work.hubState(short: true)?.text == "State unknown")
        #expect(AccountPage.hubNote(owner: false).contains("Only the hub’s owners see its state, sign it in again"))
    }

    @Test func someoneWhoIsNoOwnerIsToldAnOwnerHasToSignIn() throws {
        var machines = hubLoginFleetMachines(member: true, now: now)
        let at = try #require(machines[0].accounts.firstIndex { $0.accountId == "vault-work" })
        machines[0].accounts[at].needsLogin = now.ISO8601Format()
        let overview = overview([:], machines: machines)
        let work = try login("work", in: overview)
        #expect(overview.signedOutOnHub.map(\.id) == [work.id] && overview.signedOut.isEmpty)
        #expect(!work.canSignInOnHub)
        #expect(work.signedOutOnHubDetail.hasSuffix("until an owner of the hub signs in again."))
    }

    /// Signing in again on the hub is what turns the pages' "Signed out" to "Ready".
    @Test func signingInAgainUpdatesWhatThePagesShow() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        fleet.setMachinesForTesting(hubLoginFleetMachines())
        #expect(fleet.loginHubs == ["h-hub"])
        let hub = FakeLoginsHub()
        hub.logins = try #require(hubLoginFleetLogins()["h-hub"])
        let logins = hub.model { fleet.keep($0, of: "h-hub") }
        await logins.reload()
        #expect(ProvidersOverview(fleet: fleet).status == "4 accounts · 1 needs sign-in")
        let work = try #require(ProvidersOverview(fleet: fleet).signedOutOnHub.first)
        #expect(LoginAdder(fleet: fleet, again: work)?.again?.name == "claude-ada@example.com.json")
        let adder = LoginAdder(logins: logins, again: work.listed)
        await adder.start()
        adder.address = "http://localhost:54545/callback?code=good&state=state1"
        #expect(await adder.complete())
        #expect(ProvidersOverview(fleet: fleet).status == "4 accounts")
        fleet.setMachinesForTesting(hubLoginFleetMachines(member: true))
        #expect(fleet.loginHubs.isEmpty)
    }
}

/// "Ready" is only what a connected hub says now.
@MainActor struct HubLoginStateAgeTests {
    private func states(_ fleet: Fleet, now: Date = .now) -> [String] {
        ProvidersOverview(fleet: fleet).accounts.groups.flatMap(\.logins)
            .filter { $0.account.accountId == "vault-work" }.compactMap { $0.hubState(now: now)?.text }
    }

    private func away(_ machines: [Machine]) -> [Machine] {
        machines.map { machine in
            var machine = machine
            if machine.isHub { machine.connection = .disconnected(error: "gone") }
            return machine
        }
    }

    @Test func aHubThatWentAwaySaysNothingOfItsLogins() async throws {
        let machines = hubLoginFleetMachines()
        let (fleet, client) = try LoginHubsClient.fleet(machines, logins: hubLoginFleetLogins(.active))
        await fleet.refreshProviderLogins()
        #expect(states(fleet) == ["Ready"])
        fleet.setMachinesForTesting(away(machines))
        #expect(states(fleet) == ["State unknown"])
        // Back, it has yet to say.
        fleet.setMachinesForTesting(machines)
        #expect(states(fleet) == ["State unknown"])
        client.logins = hubLoginFleetLogins(.needsSignIn)
        await fleet.refreshProviderLogins()
        #expect(states(fleet) == ["Signed out"])
        #expect(ProvidersOverview(fleet: fleet).signedOutOnHub.map(\.canSignInOnHub) == [true])
        // Away, it can't be signed in again there, nor by an answer that arrives late.
        fleet.setMachinesForTesting(away(machines))
        fleet.keep(client.logins["h-hub"], of: "h-hub")
        #expect(ProvidersOverview(fleet: fleet).signedOutOnHub.isEmpty)
        #expect(states(fleet) == ["State unknown"])
    }

    @Test func aHubThatDoesNotListItsLoginsSaysNothingOfThem() async throws {
        let (fleet, client) = try LoginHubsClient.fleet(hubLoginFleetMachines(), logins: hubLoginFleetLogins(.active))
        await fleet.refreshProviderLogins()
        #expect(states(fleet) == ["Ready"])
        client.logins = [:]
        await fleet.refreshProviderLogins()
        #expect(states(fleet) == ["State unknown"])
    }

    @Test func aPollThatChangesNothingRedrawsNothing() async throws {
        let (fleet, client) = try LoginHubsClient.fleet(hubLoginFleetMachines(), logins: hubLoginFleetLogins(.active))
        await fleet.refreshProviderLogins()
        let redraws = Mutex(0)
        withObservationTracking { _ = fleet.providerLogins } onChange: { redraws.withLock { $0 += 1 } }
        await fleet.refreshProviderLogins()
        #expect(redraws.withLock { $0 } == 0)
        client.logins = [:]
        await fleet.refreshProviderLogins()
        #expect(redraws.withLock { $0 } == 1)
    }

    @Test func whatAHubSaidBeforeThePageOpenedAgainIsForgotten() async throws {
        let (fleet, client) = try LoginHubsClient.fleet(hubLoginFleetMachines(), logins: hubLoginFleetLogins(.active))
        await fleet.refreshProviderLogins()
        client.holds = true
        // A poll later it still holds, while the hub is asked again.
        let soon = Task { await fleet.refreshProviderLogins(now: .now.addingTimeInterval(31)) }
        #expect(await eventually { client.waiting.count == 1 })
        #expect(states(fleet) == ["Ready"])
        client.release()
        await soon.value
        let later = Task { await fleet.refreshProviderLogins(now: .now.addingTimeInterval(3600)) }
        #expect(await eventually { client.waiting.count == 1 })
        #expect(states(fleet) == ["State unknown"])
        client.release()
        await later.value
        #expect(states(fleet) == ["Ready"])
    }

    #if os(macOS)
    /// A login that expires, and a cooldown that ends, with no event from the hub. Each wait ends
    /// with the change it is for, however long a busy Mac takes to draw the page; the limit only
    /// ends one that never comes.
    @Test(.timeLimit(.minutes(10)), arguments: ["providers", "account"])
    func aPageLeftOpenNoticesAChange(page: String) async throws {
        let (fleet, client) = try LoginHubsClient.fleet(hubLoginFleetMachines(), logins: hubLoginFleetLogins(.active))
        fleet.providerLoginsPoll = .milliseconds(50)
        let id = ProviderAccounts.hubKey(provider: "claude", name: "claude-ada@example.com.json", hub: "h-hub")
        let content = page == "account" ? AnyView(AccountPage(fleet: fleet, loginId: id))
            : AnyView(ProvidersView(fleet: fleet, sheet: .constant(nil)))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 700),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = NSHostingView(rootView: content)
        window.orderFront(nil)
        defer { window.orderOut(nil); window.contentView = nil }
        func shows(_ state: String) async -> Bool {
            for await now in Observations({ self.states(fleet) }) where now == [state] { return true }
            return false
        }
        #expect(await shows("Ready"))
        client.logins = hubLoginFleetLogins(.needsSignIn)
        #expect(await shows("Signed out"))
        client.logins = hubLoginFleetLogins(.coolingDown)
        #expect(await shows("Cooling down"))
        client.logins = hubLoginFleetLogins(.active)
        #expect(await shows("Ready"))
    }
    #endif
}

/// Hubs that each have a login of the same name, and a hub this device has twice.
@MainActor struct SeveralHubsLoginTests {
    private static let name = "claude-ada@example.com.json"

    private func host(_ id: HostId, seen: Date = .now) -> FleetHost {
        FleetHost(hostId: id, hostName: id, online: true, lastSeen: seen.ISO8601Format())
    }

    private func login(_ state: ProviderLoginState) -> [ProviderLogin] {
        [ProviderLogin(name: Self.name, provider: "claude", label: "Work", email: "ada@example.com", pin: "work",
                       state: state, until: nil, message: nil)]
    }

    private let account = hubLoginAccount("work", name: Self.name, label: "Work", email: "ada@example.com")

    private func logins(_ machines: [Machine], _ said: [HostId: [ProviderLogin]]) -> [ProviderAccounts.Login] {
        ProviderAccounts(machines: machines, hubLogins: said).groups.flatMap(\.logins)
    }

    @Test func eachHubsLoginShowsItsOwnState() throws {
        let machines = [
            machine("mbp", name: "mbp", sessions: [], accounts: [account]),
            machine("desk", name: "desk", sessions: [], accounts: [account]),
            machine("h-home", name: "home", sessions: [], hosts: [host("mbp")]),
            machine("h-office", name: "office", sessions: [], hosts: [host("desk")]),
        ]
        let accounts = ProviderAccounts(machines: machines, hubLogins: ["h-home": login(.active),
                                                                        "h-office": login(.needsSignIn)])
        let overview = ProvidersOverview(accounts: accounts, versions: ProviderVersions(machines: machines), installs: [:])
        #expect(overview.status == "2 accounts · 1 needs sign-in")
        let logins = accounts.groups.flatMap(\.logins)
        let home = try #require(logins.first { $0.hub?.hostId == "h-home" })
        let office = try #require(logins.first { $0.hub?.hostId == "h-office" })
        #expect(home.id != office.id)
        #expect(home.hubState()?.text == "Ready" && home.on.map(\.hostId) == ["mbp"])
        #expect(office.hubState()?.text == "Signed out" && office.on.map(\.hostId) == ["desk"])
        // The one signed out needs you, and signs in again on its own hub.
        #expect(overview.signedOutOnHub.map(\.id) == [office.id] && office.canSignInOnHub)
        #expect(ProviderAccountRow.subtitle(office) == "Hub login · Work · all machines on office")
        // A machine's row opens its own hub's, whose usage is its machines'.
        #expect(ProviderAccounts.key(account, on: "desk", in: machines) == office.id)
        let usage = { (id: HostId, hits: UInt64) in
            MachineUsage(hostId: id, name: id, accounts: [account], totals: [],
                         failovers: [FailoverTotal(accountId: "vault-work", limitHits: hits, failoversOut: 0, failoversIn: 0)])
        }
        let report = UsageReport([usage("mbp", 1), usage("desk", 4)], in: machines)
        #expect(report.logins[home.id]?.limitHits == 1 && report.logins[office.id]?.limitHits == 4)
    }

    @Test(.timeLimit(.minutes(10))) func aSlowHubHoldsUpNoOther() async throws {
        let (fleet, client) = try LoginHubsClient.fleet([
            machine("mbp", name: "mbp", sessions: [], accounts: [account]),
            machine("h-slow", name: "slow", sessions: [], hosts: [host("desk")]),
            machine("h-home", name: "home", sessions: [], hosts: [host("mbp")]),
        ], logins: ["h-home": login(.active), "h-slow": login(.active)])
        fleet.providerLoginsPoll = .milliseconds(50)
        client.slow = ["h-slow"]
        let poll = Task { await fleet.pollProviderLogins() }
        func says(_ state: ProviderLoginState) async -> Bool {
            for await now in Observations({ fleet.providerLogins["h-home"]?.first?.state }) where now == state { return true }
            return false
        }
        #expect(await says(.active))
        client.logins["h-home"] = login(.needsSignIn)
        #expect(await says(.needsSignIn))
        #expect(fleet.providerLogins["h-slow"] == nil)
        poll.cancel()
        client.slow = []
        client.release()
        await poll.value
    }

    @Test func aHubSavedTwiceSaysTheStateOfItsConnectedCopy() throws {
        // The copy under its old host id comes first, and may have heard last, before it dropped.
        var old = machine("h-old", name: "home", sessions: [], hosts: [host("mbp")],
                          connection: .disconnected(error: "gone"))
        var new = machine("h-new", name: "home", sessions: [], hosts: [host("mbp", seen: .now.addingTimeInterval(-60))])
        old.fingerprint = "AB12"
        new.fingerprint = "ab12"
        let machines = [machine("mbp", name: "mbp", sessions: [], accounts: [account]), old, new]
        let shown = try #require(logins(machines, ["h-new": login(.active)]).first)
        #expect(shown.hub?.hostId == "h-new")
        #expect(shown.hubState()?.text == "Ready")
        // With both connected, the same one whichever heard from the machine last.
        old.connection = .connected
        #expect(AccountPage.hub(of: ["mbp"], in: [old, new])?.hostId == "h-old")
        old.hosts = [host("mbp", seen: .now.addingTimeInterval(-120))]
        #expect(AccountPage.hub(of: ["mbp"], in: [old, new])?.hostId == "h-old")
    }

    @Test func aMachineThatMovedToAnotherHubShowsThatHubs() throws {
        let machines = [
            machine("mbp", name: "mbp", sessions: [], accounts: [account]),
            // The hub it left still lists it.
            machine("h-left", name: "left", sessions: [], hosts: [host("mbp", seen: .now.addingTimeInterval(-86_400))]),
            machine("h-now", name: "now", sessions: [], hosts: [host("mbp")]),
        ]
        let shown = try #require(logins(machines, ["h-left": login(.active), "h-now": login(.needsSignIn)]).first)
        #expect(shown.hub?.hostId == "h-now")
        #expect(shown.hubState()?.text == "Signed out")
    }
}

struct HubLoginAccountsTests {
    @MainActor @Test func aNewSessionStartsOnAHubLoginBeforeTheMachinesOwn() throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        fleet.setMachinesForTesting(hubLoginFleetMachines())
        // work-mbp's own Main has the most room, but the hub's Ops comes first; Spare, a
        // fallback, comes after every other hub login.
        #expect(fleet.defaultAccount(on: "work-mbp", projectId: nil, provider: "claude")?.accountId == "vault-ops")
        let own = hubLoginFleetMachines()[0].accounts.filter { $0.hubLogin == nil }
        #expect(fleet.pick(own)?.accountId == "main")
        // Hub, which picks a hub login with room itself, comes before them all.
        let hub = Account(accountId: "hub-claude", provider: "claude", label: "Hub", configDir: nil, email: nil,
                          usage: [], endpoint: "http://127.0.0.1:1/_", hubProxy: true)
        #expect(fleet.pick(hubLoginFleetMachines()[0].accounts + [hub])?.accountId == "hub-claude")
    }

    @Test func eachHubLoginIsItsOwnAccountUnderItsLabel() throws {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let logins = ProviderAccounts(machines: hubLoginFleetMachines(now: now), now: now).groups.flatMap(\.logins)
        // Three hub logins on one endpoint, and the host's own login on Work's email: four.
        #expect(logins.count == 4)
        let work = try #require(logins.first { $0.id == ProviderAccounts.hubKey(provider: "claude",
                                                                                      name: "claude-ada@example.com.json", hub: "h-hub") })
        // Its email first, as that is who it is; the hub owner's label beside it.
        #expect(work.title == "ada@example.com" && work.subtitle == "Work")
        #expect(work.throughHub && work.hub?.name == "home-hub")
        #expect(work.hubLogin == "claude-ada@example.com.json" && work.endpoint == nil)
        #expect(work.on.map(\.name) == ["work-mbp", "trash-can-01"] && work.missing.isEmpty)
        #expect(work.session?.percentLeft == 58 && work.weekly?.percentLeft == 19)
        // A login its owner never named shows its email once.
        let ops = try #require(logins.first { $0.account.accountId == "vault-ops" })
        #expect(ops.title == "ops@example.com" && ops.subtitle == nil)
        let spare = try #require(logins.first { $0.account.accountId == "vault-spare" })
        #expect(spare.fallbackOn.count == 2 && spare.session == nil)
        let main = try #require(logins.first { $0.account.accountId == "main" })
        #expect(main.title == "ada@example.com" && main.subtitle == "Main" && main.hubLogin == nil)
    }

    @Test func thePickerListsEachLoginOnceByItsEmail() {
        let accounts = hubLoginFleetMachines()[0].accounts
        let options = SettingsOption.accounts(accounts, current: "main")
        // Work is the hub's login of Main's email: one row, the current one.
        #expect(options.map(\.id) == ["main", "vault-ops", "vault-spare"])
        #expect(options.map(\.title) == ["ada@example.com", "ops@example.com", "Spare"])
        #expect(options.allSatisfy { $0.subtitle == nil })
        #expect(options[0].usage == 5)
        // With none picked, the login is whichever of the two is not signed out here.
        var signedOut = accounts
        signedOut[0].needsLogin = "2026-12-01T00:00:00Z"
        #expect(SettingsOption.accounts(signedOut, current: nil).map(\.id) == ["vault-work", "vault-ops", "vault-spare"])
    }

    @Test func anAccountOnAnApiServersKeySaysSo() {
        let vault = Account(accountId: "vault", provider: "claude", label: "Vault", configDir: nil, email: nil,
                            usage: [], endpoint: "https://cpa.lan:8317")
        let cursor = Account(accountId: "cursor", provider: "cursor", label: "Cursor", configDir: nil, email: nil, usage: [])
        let options = SettingsOption.accounts(hubLoginFleetMachines()[0].accounts + [cursor, vault], current: "main")
        // Grouped by provider: Vault joins the Claude rows, above Cursor.
        #expect(options.map(\.id) == ["main", "vault-ops", "vault-spare", "vault", "cursor"])
        #expect(options[3].title == "Vault" && options[3].subtitle == "API key")
        #expect(SettingsSection.accounts([cursor], current: nil) { _ in }.caption == nil)
        #expect(SettingsSection.accounts([cursor, vault], current: nil) { _ in }.caption == nil)
        #expect(SettingsSection.accounts(hubLoginFleetMachines()[0].accounts, current: nil) { _ in }.caption != nil)
    }

    @Test func pickingAHubLoginSwitchesTheSessionToIt() {
        var chosen: [SettingsOption.ID] = []
        let section = SettingsSection(kind: .account,
                                      options: SettingsOption.accounts(hubLoginFleetMachines()[0].accounts, current: "main")) {
            chosen.append($0)
        }
        section.perform(.option(.account, "vault-spare"))
        section.perform(.option(.account, "main"))
        #expect(chosen == ["vault-spare"])
    }

    @Test func aHubLoginsPageFindsTheHubOfItsHosts() {
        let machines = hubLoginFleetMachines()
        #expect(AccountPage.hub(of: ["trash-can-01"], in: machines)?.hostId == "h-hub")
        #expect(AccountPage.hub(of: ["elsewhere"], in: machines) == nil)
        #expect(AccountPage.hubNote(owner: true).contains("Logins tab"))
        #expect(!AccountPage.hubNote(owner: false).contains("Logins tab"))
    }
}

/// Draws hub logins as the app's dark appearance shows them, on the Mac, and on an iPhone
/// simulator when the tests run there: the hub's Logins tab with usage, a fallback mark and a
/// refused rename; the account picker; the Providers page's accounts; and a hub login's
/// Account page, for an owner and a member. Attaches each; with `HERDER_SCREENSHOT_DIR` set,
/// also writes them there.
@MainActor struct HubLoginScreenshotTests {
    #if os(macOS)
    private static let device = "mac"
    private static let pageWidth: CGFloat = 1040
    #else
    private static let device = "iphone"
    private static let pageWidth: CGFloat = 393
    #endif

    @Test func drawsTheLoginsTab() async throws {
        let fleet = try sampleFleet()
        let hub = FakeLoginsHub()
        let logins = hub.model()
        await logins.reload()
        await logins.rename(logins.logins[2], to: String(repeating: "x", count: 65))
        let page = HubPage(fleet: fleet, hub: "h-hub", tab: .logins,
                             secrets: HubSecrets(hub: "h-hub") { _ in .applied }, logins: logins)
        try await shoot(page, width: Self.pageWidth, height: Self.device == "mac" ? 520 : 760,
                        named: "hub-logins-\(Self.device).png")
    }

    @Test func drawsThePicker() async throws {
        let section = SettingsSection(kind: .account,
                                      options: SettingsOption.accounts(hubLoginFleetMachines()[0].accounts,
                                                                       current: "vault-work")) { _ in }
        let menu = VStack(alignment: .leading, spacing: 0) {
            SettingsSectionRows(section: section, highlighted: .constant(nil), expanded: .constant(nil)) { _ in }
        }
        .padding(6)
        .frame(width: 340)
        .background(Theme.raised, in: .rect(cornerRadius: 10))
        .padding(20)
        try await shoot(menu, width: 380, height: 260, named: "hub-logins-picker-\(Self.device).png")
    }

    @Test func drawsTheProvidersAccounts() async throws {
        let machines = hubLoginFleetMachines()
        let overview = ProvidersOverview(accounts: ProviderAccounts(machines: machines, hubLogins: hubLoginFleetLogins()),
                                         versions: ProviderVersions(machines: machines), installs: [:])
        let page = ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                ProvidersPage(overview: overview, actions: ProvidersPage.Actions(
                    open: { _ in }, signIn: { _ in }, retry: { _ in }, fix: { _ in }, install: { _ in }, setUp: {},
                    addAccount: {}))
            }
            .padding(20)
        }
        try await shoot(page, width: Self.pageWidth, height: 560, named: "hub-logins-providers-\(Self.device).png")
    }

    /// Three hubs with a login of one name: in use on the first, signed out on the second, and
    /// the third away since it said its was in use.
    @Test func drawsSeveralHubsLogins() async throws {
        let name = "claude-ada@example.com.json"
        let account = hubLoginAccount("work", name: name, label: "Work", email: "ada@example.com", session: 42, week: 81)
        let login = { (state: ProviderLoginState) in
            [ProviderLogin(name: name, provider: "claude", label: "Work", email: "ada@example.com", pin: "work",
                           state: state, until: nil, message: nil)]
        }
        let hosts = ["work-mbp", "office-mini", "studio-mac"]
        let hubs = zip(["home-hub", "office-hub", "studio-hub"], hosts).map { hub, host in
            machine(hub, name: hub, sessions: [], hosts: [FleetHost(hostId: host, hostName: host, online: true,
                                                                    lastSeen: Date.now.ISO8601Format())])
        }
        let machines = hosts.map { machine($0, name: $0, sessions: [], accounts: [account]) } + hubs
        let (fleet, _) = try LoginHubsClient.fleet(machines, logins: [
            "home-hub": login(.active), "office-hub": login(.needsSignIn), "studio-hub": login(.active),
        ])
        await fleet.refreshProviderLogins()
        var away = machines
        away[away.count - 1].connection = .disconnected(error: "gone")
        fleet.setMachinesForTesting(away)
        let page = ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                ProvidersPage(overview: ProvidersOverview(fleet: fleet), actions: ProvidersPage.Actions(
                    open: { _ in }, signIn: { _ in }, retry: { _ in }, fix: { _ in }, install: { _ in }, setUp: {},
                    addAccount: {}))
            }
            .padding(20)
        }
        try await shoot(page, width: Self.pageWidth, height: 480, named: "hub-logins-several-hubs-\(Self.device).png")
    }

    @Test(arguments: [false, true])
    func drawsAHubLoginsAccountPage(member: Bool) async throws {
        let fleet = try sampleFleet(member: member)
        let page = VStack(spacing: 0) {
            PageTrail(crumbs: ["Providers", "Work"]) { _ in }
            AccountPage(fleet: fleet, loginId: ProviderAccounts.hubKey(provider: "claude",
                                                                          name: "claude-ada@example.com.json", hub: "h-hub"))
        }
        try await shoot(page, width: Self.pageWidth, height: Self.pageWidth > 500 ? 1000 : 1150,
                        named: "account-hub-login\(member ? "-member" : "")-\(Self.device).png")
    }

    private func sampleFleet(member: Bool = false) throws -> Fleet {
        let logins = hubLoginFleetLogins()
        let (fleet, _) = try LoginHubsClient.fleet(hubLoginFleetMachines(member: member), logins: logins)
        // The hub lists its logins to its owners only.
        if !member { fleet.providerLogins = logins }
        return fleet
    }

    private func shoot(_ content: some View, width: CGFloat, height: CGFloat, named name: String) async throws {
        let root = content.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(Theme.canvas).environment(\.colorScheme, .dark)
        #if os(macOS)
        let host = NSHostingView(rootView: root)
        host.appearance = NSAppearance(named: .darkAqua)
        host.frame = NSRect(x: 0, y: 0, width: width, height: height)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<5 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        #else
        let controller = UIHostingController(rootView: root)
        controller.overrideUserInterfaceStyle = .dark
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: width, height: height))
        window.overrideUserInterfaceStyle = .dark
        window.rootViewController = controller
        window.makeKeyAndVisible()
        for _ in 0..<5 {
            controller.view.layoutIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let format = UIGraphicsImageRendererFormat()
        format.scale = 3
        // A test has no scene to show the window in: draw its layers.
        let image = UIGraphicsImageRenderer(bounds: window.bounds, format: format).image { context in
            controller.view.layer.render(in: context.cgContext)
        }
        let png = try #require(image.pngData())
        #endif
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }
}
