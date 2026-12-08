import Foundation
import Herder
@testable import HerderKit
import Testing

struct ProvidersTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func account(_ id: AccountId, email: String, used: [String: Double] = [:]) -> Account {
        let resets = ISO8601DateFormatter().string(from: now.addingTimeInterval(3_600))
        return Account(accountId: id, provider: "claude", label: id, configDir: nil, email: email,
                       usage: used.map { UsageWindow(window: $0.key, usedPercent: $0.value, resetsAt: resets) },
                       fallback: false)
    }

    @Test func headroomIsPlentyUntilThirtyPercentLeftAndNearlyOutAtTen() {
        #expect(Headroom(percentLeft: 100) == .plenty)
        #expect(Headroom(percentLeft: 31) == .plenty)
        #expect(Headroom(percentLeft: 30) == .low)
        #expect(Headroom(percentLeft: 11) == .low)
        #expect(Headroom(percentLeft: 10) == .nearlyOut)
        #expect(WindowLeft(percentUsed: 120, resets: "").headroom == .nearlyOut)
        #expect(Headroom.nearlyOut < .low && Headroom.low < .plenty)
    }

    /// A signed-out login's callout says what fails, and since when once the daemon knows.
    @Test func aSignedOutLoginSaysWhatFailsAndSinceWhen() {
        #expect(ProvidersPage.signedOutDetail(nil) == "Sessions there fail until it signs in again")
        #expect(ProvidersPage.signedOutDetail(Date.now.addingTimeInterval(-600))
            .hasPrefix("Sessions there fail until it signs in again · signed out "))
    }

    @Test func theTightestWindowIsTheHeadlineAndLoginsNeedingAttentionComeFirst() {
        let machines = [
            machine("a", name: "laptop", sessions: [], accounts: [
                account("calm", email: "a@example.com", used: ["five_hour": 10, "seven_day": 20]),
                account("tight", email: "b@example.com", used: ["five_hour": 5, "seven_day": 92]),
                account("low", email: "c@example.com", used: ["five_hour": 75]),
                account("quiet", email: "d@example.com"),
            ]),
            machine("b", name: "server", sessions: [], accounts: [
                account("calm", email: "a@example.com", used: ["five_hour": 10, "seven_day": 20]),
                account("tight", email: "b@example.com", used: ["five_hour": 5, "seven_day": 92]),
                account("low", email: "c@example.com", used: ["five_hour": 75]),
                account("quiet", email: "d@example.com"),
            ]),
        ]
        let logins = ProviderAccounts(machines: machines, now: now).groups[0].logins
        #expect(logins.map(\.email) == ["b@example.com", "c@example.com", "a@example.com", "d@example.com"])
        let tight = logins[0]
        #expect(tight.tightest?.label == "Weekly")
        #expect(tight.tightest?.window.percentLeft == 8)
        #expect(tight.headroom == .nearlyOut)
        #expect(tight.needsAttention)
        #expect(logins[1].headroom == .low)
        #expect(!logins[2].needsAttention)
        #expect(logins[2].tightest?.label == "Weekly")
        // A login that reports no windows has plenty, as far as anyone knows.
        #expect(logins[3].tightest == nil && logins[3].headroom == .plenty && !logins[3].needsAttention)
    }

    @Test func aLoginMissingOnAMachineNeedsAttentionWithRoomToSpare() {
        let machines = [
            machine("a", name: "laptop", sessions: [], accounts: [
                account("here", email: "a@example.com", used: ["five_hour": 1]),
                account("both", email: "b@example.com", used: ["five_hour": 50]),
            ]),
            machine("b", name: "server", sessions: [], accounts: [
                account("both", email: "b@example.com", used: ["five_hour": 50]),
            ]),
        ]
        let logins = ProviderAccounts(machines: machines, now: now).groups[0].logins
        #expect(logins.map(\.email) == ["a@example.com", "b@example.com"])
        #expect(logins[0].headroom == .plenty && logins[0].needsAttention)
    }

    @Test func aResetAlreadyPastSaysNothing() throws {
        let past = ISO8601DateFormatter().string(from: now.addingTimeInterval(-60))
        let stale = Account(accountId: "stale", provider: "claude", label: "stale", configDir: nil, email: "a@example.com",
                            usage: [UsageWindow(window: "five_hour", usedPercent: 40, resetsAt: past)], fallback: false)
        let login = try #require(ProviderAccounts(machines: [machine("a", name: "laptop", sessions: [], accounts: [stale])],
                                                  now: now).groups.first?.logins.first)
        #expect(login.session?.resets == "" && login.session?.resetsAt == nil)
        let fresh = try #require(ProviderAccounts(machines: [machine("a", name: "laptop", sessions: [], accounts: [
            account("fresh", email: "a@example.com", used: ["five_hour": 40]),
        ])], now: now).groups.first?.logins.first)
        #expect(fresh.session?.resets == "1h 0m")
    }

    @Test func theMachinesCellNamesOneMachineAndCountsSeveral() throws {
        let one = [machine("a", name: "laptop", sessions: [], accounts: [account("x", email: "a@example.com")])]
        #expect(ProviderAccounts(machines: one, now: now).groups.first?.logins.first?.machines == "laptop")
        let two = one + [machine("b", name: "server", sessions: [], accounts: [account("x", email: "a@example.com")])]
        #expect(ProviderAccounts(machines: two, now: now).groups.first?.logins.first?.machines == "laptop, server")
    }

    @Test func accountsAreAddedOnMachinesThisDeviceOwnsAndReaches() {
        let hub = FleetHost(hostId: "a", hostName: "laptop", online: true, lastSeen: "2026-01-01T00:00:00Z")
        let machines = [
            machine("a", name: "laptop", sessions: []),
            machine("b", name: "server", sessions: [], role: .member),
            machine("c", name: "mini", sessions: [], connection: .connecting),
            machine("d", name: "hub", sessions: [], hosts: [hub]),
            machine("e", name: "never connected", sessions: [], role: nil),
        ]
        let targets = AccountTarget.all(machines, provider: "claude")
        #expect(targets == [
            .init(hostId: "a", name: "laptop", problem: nil),
            .init(hostId: "b", name: "server", problem: "Member — can’t add accounts", owner: false),
            .init(hostId: "c", name: "mini", problem: "Not connected"),
        ])
        // A machine without the provider's CLI offers to install it, where herder can.
        let missing = { (canInstall: Bool) in
            ProviderStatus(provider: "cursor", installed: false, version: nil, binary: nil, canInstall: canInstall,
                           canUpdate: false)
        }
        let bare = [machine("f", name: "desk", sessions: [], providers: [missing(true)]),
                    machine("g", name: "nas", sessions: [], providers: [missing(false)])]
        #expect(AccountTarget.all(bare, provider: "cursor") == [
            .init(hostId: "f", name: "desk", problem: "Cursor isn’t installed", installable: true),
            .init(hostId: "g", name: "nas", problem: "Cursor isn’t installed"),
        ])
        #expect(AccountTarget.all(bare, provider: "claude").allSatisfy { $0.problem == nil })
    }
}

struct ProvidersOverviewTests {
    @Test func theStatusCountsAccountsSignInsAndUpdatesNotAlreadyRunning() {
        let overview = ProvidersFixture.overview()
        // Claude on trash-can-01 can update; Codex on both is updating or queued already.
        #expect(overview.updatable.map(\.machine) == ["trash-can-01"])
        #expect(overview.versions.updatable.count == 3)
        #expect(overview.status == "5 accounts · 1 needs sign-in · 1 update")
    }

    @Test func aSignedOutAccountAndAFailedInstallNeedYou() throws {
        let overview = ProvidersFixture.overview()
        let signedOut = try #require(overview.signedOut.first)
        #expect(overview.signedOut.count == 1)
        #expect(signedOut.accountId == "ops" && signedOut.place.name == "trash-can-01")
        #expect(signedOut.login.signedOutEverywhere && signedOut.login.needsAttention)
        #expect(overview.failedInstalls.map(\.machine) == ["trash-can-01"])
        #expect(overview.failedInstalls.first?.provider == "opencode")
        #expect(overview.needsAttention)
    }

    @Test func eachCellShowsItsInstallJob() throws {
        let overview = ProvidersFixture.overview()
        let codex = try #require(overview.versions.rows.first { $0.provider == "codex" })
        #expect(codex.latest == "0.51.2")
        #expect(codex.cells.map { overview.job($0) } == [.installing, .queued, nil])
    }

    @Test func aQuietFleetSaysOnlyHowManyAccounts() {
        let machines = [machine("a", name: "laptop", sessions: [], accounts: [
            Account(accountId: "main", provider: "claude", label: "main", configDir: nil, email: "a@example.com", usage: []),
        ])]
        let overview = ProvidersOverview(accounts: ProviderAccounts(machines: machines),
                                         versions: ProviderVersions(machines: machines), installs: [:])
        #expect(overview.status == "1 account")
        #expect(!overview.needsAttention)
    }

    @Test func anAccountMissingOnAMachineIsNotSomethingThatNeedsYou() {
        let machines = [
            machine("a", name: "laptop", sessions: [], accounts: [
                Account(accountId: "main", provider: "claude", label: "main", configDir: nil, email: "a@example.com", usage: []),
            ]),
            machine("b", name: "server", sessions: []),
        ]
        let overview = ProvidersOverview(accounts: ProviderAccounts(machines: machines),
                                         versions: ProviderVersions(machines: machines), installs: [:])
        #expect(!overview.gaps.isEmpty)
        #expect(!overview.needsAttention)
    }
}
