import Foundation
import Herder
@testable import HerderKit

/// The fleet of mockup §3: three machines, a Claude account signed out on one, CLIs behind,
/// updating, queued and failed.
enum ProvidersFixture {
    static func overview(now: Date = .now) -> ProvidersOverview {
        let resets = ISO8601DateFormatter().string(from: now.addingTimeInterval(2 * 3_600 + 20 * 60))
        let weekResets = ISO8601DateFormatter().string(from: now.addingTimeInterval(4 * 86_400))
        func account(_ id: AccountId, _ provider: Provider, email: String?, session: Double? = nil, week: Double? = nil,
                     signedOut: Date? = nil) -> Account {
            var usage: [UsageWindow] = []
            if let session { usage.append(UsageWindow(window: "five_hour", usedPercent: session, resetsAt: resets)) }
            if let week { usage.append(UsageWindow(window: "seven_day", usedPercent: week, resetsAt: weekResets)) }
            return Account(accountId: id, provider: provider, label: id, configDir: nil, email: email, usage: usage,
                           needsLogin: signedOut.map { ISO8601DateFormatter().string(from: $0) })
        }
        func cli(_ provider: Provider, _ version: String?, latest: String? = nil, canInstall: Bool = true) -> ProviderStatus {
            ProviderStatus(provider: provider, installed: version != nil, version: version, latestVersion: latest,
                           binary: nil, canInstall: canInstall, canUpdate: version != nil)
        }
        let work = account("work", "claude", email: "work@example.com", session: 82, week: 36)
        let codex = account("pro", "codex", email: "dev@example.com", session: 9, week: 23)
        // An endpoint account: no email or limits, one login per endpoint across machines.
        var proxy = account("claude-proxy", "claude", email: nil)
        proxy.label = "Proxy"
        proxy.endpoint = "http://127.0.0.1:8317"
        let machines = [
            machine("a", name: "work-mbp", sessions: [], accounts: [work, codex, account("cursor", "cursor", email: nil)],
                    providers: [cli("claude", "2.1.310", latest: "2.1.310"), cli("codex", "0.50.0", latest: "0.51.2"),
                                cli("grok", "0.9.4"), cli("opencode", nil)]),
            machine("b", name: "trash-can-01", sessions: [], accounts: [
                work, codex, account("ops", "claude", email: "ops@example.com", signedOut: now.addingTimeInterval(-14 * 60)),
            ], providers: [cli("claude", "2.1.303", latest: "2.1.310"), cli("codex", "0.50.0", latest: "0.51.2"),
                           cli("grok", nil), cli("opencode", nil)]),
            machine("c", name: "draugelis", sessions: [], accounts: [proxy],
                    providers: [cli("claude", "2.1.310"), cli("codex", "0.51.2"), cli("grok", nil, canInstall: false),
                                cli("opencode", "1.4.0")]),
        ]
        return ProvidersOverview(accounts: ProviderAccounts(machines: machines, now: now),
                                 versions: ProviderVersions(machines: machines), installs: [
            JobKey(hostId: "a", kind: .install("codex")): .installing,
            JobKey(hostId: "b", kind: .install("codex")): .queued,
            JobKey(hostId: "a", kind: .install("grok")): .updated(from: "0.9.1", to: "0.9.4"),
            JobKey(hostId: "b", kind: .install("opencode")): .failed("npm: EACCES on /usr/local/lib · exit 243"),
        ], fixable: [JobKey(hostId: "b", kind: .install("opencode"))], outputs: [
            JobKey(hostId: "b", kind: .install("opencode")): """
                $ npm install -g opencode-ai@latest
                npm error code EACCES
                npm error syscall mkdir
                npm error path /usr/local/lib/node_modules/opencode-ai
                npm error errno -13
                """,
        ])
    }

    /// The week's cost of each account.
    static let report = UsageReport([
        MachineUsage(hostId: "a", name: "work-mbp", accounts: [
            Account(accountId: "work", provider: "claude", label: "work", configDir: nil, email: "work@example.com", usage: []),
            Account(accountId: "pro", provider: "codex", label: "pro", configDir: nil, email: "dev@example.com", usage: []),
        ], totals: [
            total("work", "claude", "claude-opus-4-1", 412.3),
            total("pro", "codex", "gpt-5-codex", 131.1),
        ], failovers: []),
        MachineUsage(hostId: "b", name: "trash-can-01", accounts: [
            Account(accountId: "ops", provider: "claude", label: "ops", configDir: nil, email: "ops@example.com", usage: []),
        ], totals: [total("ops", "claude", "claude-sonnet-4-5", 88.4)], failovers: []),
    ])

    /// The fleet P26.26 tidies: one email signed in on two machines, one of which has not
    /// probed it yet and goes by the label it was added under; the same email as a Codex login
    /// and as one of the hub's logins; the hub's proxy added under the label "Vault"; a hub
    /// login whose label is a typo of its email's name; logins that report no limits; and a
    /// machine that lacks most of them.
    static func tidyMachines(now: Date = .now) -> [Machine] {
        let resets = ISO8601DateFormatter().string(from: now.addingTimeInterval(2 * 3_600 + 20 * 60))
        let weekResets = ISO8601DateFormatter().string(from: now.addingTimeInterval(4 * 86_400))
        func windows(_ session: Double?, _ week: Double?) -> [UsageWindow] {
            [session.map { UsageWindow(window: "five_hour", usedPercent: $0, resetsAt: resets) },
             week.map { UsageWindow(window: "seven_day", usedPercent: $0, resetsAt: weekResets) }].compactMap(\.self)
        }
        func login(_ id: AccountId, _ provider: Provider, label: String, email: String?, session: Double? = nil,
                   week: Double? = nil, configDir: String? = nil) -> Account {
            Account(accountId: id, provider: provider, label: label, configDir: configDir, email: email,
                    usage: windows(session, week))
        }
        func hubLogin(_ pin: String, label: String, email: String, session: Double? = nil, week: Double? = nil,
                      fallback: Bool = false) -> Account {
            Account(accountId: "vault-\(pin)", provider: "claude", label: label, configDir: nil, email: email,
                    usage: windows(session, week), fallback: fallback, endpoint: "http://10.0.0.5:8317",
                    keySecret: AccountDraft.hubKeySecret, hubLogin: "claude-\(email).json")
        }
        let proxy = Account(accountId: "vault", provider: "claude", label: "Vault", configDir: nil, email: nil, usage: [],
                            endpoint: "http://10.0.0.5:8317", keySecret: AccountDraft.hubKeySecret)
        let hubLogins = [
            hubLogin("sam", label: "sam@example.com", email: "sam@example.com", session: 18, week: 64),
            hubLogin("security", label: "Sam Security", email: "sam.security@example.com", session: 4, week: 22),
            hubLogin("spare", label: "Spare", email: "spare@example.com", fallback: true),
        ]
        let host = { (id: HostId) in FleetHost(hostId: id, hostName: id, online: true, lastSeen: now.ISO8601Format()) }
        return [
            machine("mac", name: "studio-mac", sessions: [], accounts: [
                login("claude", "claude", label: "Work", email: "sam@example.com", session: 41, week: 70),
                proxy,
            ] + hubLogins),
            machine("can", name: "trash-can-01", sessions: [], accounts: [
                // Not probed yet: the label it was added under is its email.
                login("claude", "claude", label: "sam@example.com", email: nil),
                login("security", "claude", label: "sam.security@example.com", email: "sam.security@example.com",
                      configDir: "~/.claude_security"),
                login("codex", "codex", label: "ChatGPT", email: "sam@example.com", session: 12, week: 30),
                login("cursor", "cursor", label: "Cursor", email: nil),
                proxy,
            ] + hubLogins),
            machine("box", name: "draugelis", sessions: [], accounts: [
                Account(accountId: "claude", provider: "claude", label: "sam@example.com", configDir: nil,
                        email: "sam@example.com", usage: windows(41, 70), fallback: false,
                        needsLogin: ISO8601DateFormatter().string(from: now.addingTimeInterval(-20 * 60))),
            ]),
            machine("hub", name: "home-hub", sessions: [], hosts: [host("mac"), host("can")]),
        ]
    }

    /// The logins of `tidyMachines`' hub as it lists them, all in use.
    static let tidyLogins: [HostId: [ProviderLogin]] = [
        "hub": ["sam@example.com", "sam.security@example.com", "spare@example.com"].map { email in
            ProviderLogin(name: "claude-\(email).json", provider: "claude", label: email, email: email, pin: email,
                          state: .active, until: nil, message: nil)
        },
    ]

    /// A fleet of long names: an email of 40-odd characters as a hub login and as a machine
    /// login, a long display label, and machines whose names run long.
    static func longNameMachines(now: Date = .now) -> [Machine] {
        let resets = ISO8601DateFormatter().string(from: now.addingTimeInterval(3 * 3_600))
        let windows = [UsageWindow(window: "five_hour", usedPercent: 74, resetsAt: resets),
                       UsageWindow(window: "seven_day", usedPercent: 31, resetsAt: resets)]
        let email = "maximilian.vandenberg-oppenheimer@longcompanyname.example.com"
        let mine = Account(accountId: "claude", provider: "claude", label: "Platform engineering on-call rotation",
                           configDir: nil, email: email, usage: windows)
        let hubLogin = Account(accountId: "hub-max", provider: "claude", label: email, configDir: nil, email: email,
                               usage: windows, endpoint: "http://10.0.0.5:8317", keySecret: AccountDraft.hubKeySecret,
                               hubLogin: "claude-\(email).json")
        let host = { (id: HostId) in FleetHost(hostId: id, hostName: id, online: true, lastSeen: now.ISO8601Format()) }
        return [
            machine("a", name: "build-server-eu-west-production-01", sessions: [], accounts: [mine, hubLogin]),
            machine("b", name: "maximilians-macbook-pro-16-inch", sessions: [], accounts: [mine, hubLogin]),
            machine("hub", name: "headquarters-hub-frankfurt", sessions: [], hosts: [host("a"), host("b")]),
        ]
    }

    /// The Providers page over `tidyMachines`.
    static func tidyOverview(now: Date = .now) -> ProvidersOverview {
        let machines = tidyMachines(now: now)
        return ProvidersOverview(accounts: ProviderAccounts(machines: machines, hubLogins: tidyLogins, now: now),
                                 versions: ProviderVersions(machines: machines), installs: [:])
    }

    private static func total(_ id: AccountId, _ provider: Provider, _ model: String, _ cost: Double) -> UsageTotal {
        UsageTotal(accountId: id, provider: provider, model: model, turns: 40, input: 1_000_000, output: 200_000,
                   cacheRead: 0, cacheWrite: 0, costUsd: cost, costEstimated: true)
    }
}
