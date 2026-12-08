#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws the hub's Secrets tab (with sets, and with none), its New set and secret sheets, the
/// confirmations that delete a secret or a set and unlink a machine, a machine's Backup and
/// Secrets sections (linked to a hub, and linked to none), and an agent's store-secret ask, at
/// a Mac's and an iPhone's width, dark and light. Attaches each; with `HERDER_SCREENSHOT_DIR`
/// set, also writes them there as `secrets-<state>-<device>-<scheme>.png`.
@MainActor struct SecretsScreenshotTests {
    private static let widths: [(device: String, width: CGFloat)] = [("mac", 1040), ("iphone", 393)]
    private static let schemes: [(name: String, scheme: ColorScheme)] = [("dark", .dark), ("light", .light)]

    @Test func drawsTheHubsSecretsTab() async throws {
        for (device, width) in Self.widths {
            for (name, scheme) in Self.schemes {
                let secrets = Self.hubSecrets(empty: false)
                await secrets.reload()
                let page = HubPage(fleet: try fleet(), hub: "h-hub", tab: .secrets, secrets: secrets,
                                   logins: FakeLoginsHub().model())
                try await shoot(page, scheme: scheme, width: width, height: width > 500 ? 1250 : 1900,
                                named: "secrets-hub-\(device)-\(name).png")
            }
        }
    }

    @Test func drawsAnEmptySecretsTab() async throws {
        for (device, width) in Self.widths {
            let secrets = Self.hubSecrets(empty: true)
            await secrets.reload()
            let page = HubPage(fleet: try fleet(), hub: "h-hub", tab: .secrets, secrets: secrets,
                               logins: FakeLoginsHub().model())
            try await shoot(page, scheme: .dark, width: width, height: 640, named: "secrets-hub-empty-\(device)-dark.png")
        }
    }

    @Test func drawsTheSheets() async throws {
        let secrets = Self.hubSecrets(empty: false)
        await secrets.reload()
        let adding = SecretEditor(secrets: secrets, set: "prod")
        adding.name = "lower case"
        _ = await adding.save()
        let replacing = SecretEditor(secrets: secrets, replacing: secrets.secrets(in: "prod")[0])
        for (device, width) in Self.widths {
            try await shoot(NewSetSheet(secrets: secrets, hub: "home-hub"), scheme: .dark, width: min(width, 560),
                            height: 260, named: "secrets-new-set-\(device)-dark.png")
            try await shoot(SecretEditorSheet(editor: adding, hub: "home-hub"), scheme: .dark, width: min(width, 560),
                            height: 480, named: "secrets-add-\(device)-dark.png")
            try await shoot(SecretEditorSheet(editor: replacing, hub: "home-hub"), scheme: .dark, width: min(width, 560),
                            height: 400, named: "secrets-replace-\(device)-dark.png")
        }
    }

    @Test func drawsTheRemovals() async throws {
        let secrets = Self.hubSecrets(empty: false)
        await secrets.reload()
        let fleet = try fleet()
        let hub = fleet.machines.first { $0.hostId == "h-hub" }
        let tab = HubSecretsTab(secrets: secrets, hub: hub)
        let machine = try #require(fleet.machines.first { $0.hostId == "work-mbp" })
        let link = LinkedHub(address: "10.0.0.9:7447", fingerprint: "ab12", backup: true, secrets: true)
        let removals = [
            ("delete-secret", tab.deletion(of: secrets.secrets(in: "prod")[0])),
            // The hub deletes only an empty set: staging.
            ("delete-set", tab.deletion(of: secrets.sets[1])),
            ("unlink", BackupSection(fleet: fleet, machine: machine, sheet: .constant(nil))
                .unlinking(from: link, named: "home-hub")),
        ]
        for (name, removal) in removals {
            for (scheme, colors) in Self.schemes {
                try await shoot(DestructiveConfirmation(action: removal), scheme: colors, width: 480, height: 640,
                                named: "secrets-\(name)-mac-\(scheme).png")
            }
        }
    }

    /// Names as long as people give them, at an iPhone's width: a long set, secret, description,
    /// hub and machine names, and a long path to store.
    @Test func drawsLongNamesOnAnIPhone() async throws {
        for (name, scheme) in Self.schemes {
            let secrets = Self.hubSecrets(empty: false, long: true)
            await secrets.reload()
            let fleet = try fleet(long: true)
            try await shoot(HubPage(fleet: fleet, hub: "h-hub", tab: .secrets, secrets: secrets,
                                    logins: FakeLoginsHub().model()),
                            scheme: scheme, width: 393, height: 2300, named: "secrets-long-hub-iphone-\(name).png")
            let hub = fleet.machines.first { $0.hostId == "h-hub" }
            let removal = HubSecretsTab(secrets: secrets, hub: hub).deletion(of: secrets.sets[secrets.sets.count - 1])
            try await shoot(DestructiveConfirmation(action: removal), scheme: scheme, width: 393, height: 760,
                            named: "secrets-long-delete-set-iphone-\(name).png")
            let machine = try #require(fleet.machines.first { $0.hostId == "work-mbp" })
            fleet.backupLinks["work-mbp"] = .linked(LinkedHub(address: "10.0.0.9:7447", fingerprint: "ab12",
                                                              backup: true, secrets: true))
            let sections = ScrollView {
                VStack(alignment: .leading, spacing: 24) {
                    BackupSection(fleet: fleet, machine: machine, sheet: .constant(nil))
                    SecretsSection(fleet: fleet, machine: machine)
                }
                .padding(16)
            }
            try await shoot(sections, scheme: scheme, width: 393, height: 520,
                            named: "secrets-long-machine-iphone-\(name).png")
            let secret = SecretStoreRequest(
                path: "~/Library/Mobile Documents/com~apple~CloudDocs/Keys/AppStoreConnect/AuthKey_9WJ4T7XQ2B.p8",
                bytes: 257, fingerprint: "2bb80d53", set: Self.longSet,
                name: "APP_STORE_CONNECT_PRIVATE_KEY_FOR_TESTFLIGHT", description: "App Store Connect API key", deleteFileAfter: true)
            let card = Self.card(secret, fleet: fleet, preset: StoreAskPreset(hub: try #require(hub), sets: ["prod", "staging"]))
            try await shoot(card.padding(16), scheme: scheme, width: 393, height: 600,
                            named: "secrets-long-store-ask-iphone-\(name).png")
        }
    }

    @Test func drawsAMachinesBackupAndSecrets() async throws {
        for (device, width) in Self.widths {
            for (name, scheme) in Self.schemes {
                for linked in [true, false] {
                    let fleet = try fleet()
                    let machine = try #require(fleet.machines.first { $0.hostId == "work-mbp" })
                    fleet.backupLinks["work-mbp"] = linked
                        ? .linked(LinkedHub(address: "10.0.0.9:7447", fingerprint: "ab12", backup: true, secrets: true))
                        : .nowhere(localHub: false)
                    let view = ScrollView {
                        VStack(alignment: .leading, spacing: 24) {
                            BackupSection(fleet: fleet, machine: machine, sheet: .constant(nil))
                            SecretsSection(fleet: fleet, machine: machine)
                        }
                        .padding(20)
                    }
                    try await shoot(view, scheme: scheme, width: width, height: width > 500 ? 520 : 760,
                                    named: "secrets-machine-\(linked ? "linked" : "unlinked")-\(device)-\(name).png")
                }
            }
        }
    }

    @Test func drawsAnAgentsStoreSecretAsk() async throws {
        let secret = SecretStoreRequest(
            path: "~/Downloads/AuthKey_9WJ.p8", bytes: 257, fingerprint: "2bb80d53", set: "personal",
            name: "ASC_PRIVATE_KEY", description: "App Store Connect API key", deleteFileAfter: true)
        for (device, width) in Self.widths {
            for (name, scheme) in Self.schemes {
                let paired = try fleet()
                let hub = try #require(paired.machines.first { $0.hostId == "h-hub" })
                let card = Self.card(secret, fleet: paired, preset: StoreAskPreset(hub: hub, sets: ["personal", "prod"]))
                    .frame(maxWidth: 560, alignment: .leading)
                    .padding(20)
                try await shoot(card, scheme: scheme, width: width, height: 440,
                                named: "secrets-store-ask-\(device)-\(name).png")
            }
        }
    }

    /// An agent's `store_secret` of `secret` as the app shows it: in its `RequestCard`, with the
    /// hub and its sets in `preset`, which a test has no machine to ask for.
    private static func card(_ secret: SecretStoreRequest, fleet: Fleet, preset: StoreAskPreset) -> some View {
        let session = SessionSummary(
            key: SessionKey(hostId: "work-mbp", sessionId: "s1"), title: "Ship the TestFlight build",
            project: "app", branch: "", machine: "work-mbp", state: .needsYou, activity: "", age: "now")
        var request = PendingRequest(requestId: "store-1", session: session,
                                     kind: .approval(summary: "Store the secret \(secret.name)"), since: .now, age: "now")
        request.secret = secret
        return RequestCard(request: request, fleet: fleet).environment(\.storeAskPreset, preset)
    }

    /// A hub with two sets: `prod` granted to work-mbp with two secrets, `staging` granted to
    /// work-mbp and empty; and three recent fetches. Or none of that.
    private static func hubSecrets(empty: Bool, long: Bool = false) -> HubSecrets {
        let now = Date.now
        func at(_ minutes: Double) -> String { now.addingTimeInterval(-minutes * 60).formatted(.iso8601) }
        var sets = empty ? [] : [
            SecretSet(name: "prod", hosts: ["work-mbp"], hostUse: []),
            SecretSet(name: "staging", hosts: ["work-mbp"], hostUse: []),
        ]
        var secrets = empty ? [] : [
            SecretInfo(set: "prod", name: "STRIPE_API_KEY", description: "Charges customers in the checkout service",
                       updatedAt: at(60 * 24 * 3)),
            SecretInfo(set: "prod", name: "ASC_PRIVATE_KEY", description: "App Store Connect API key for TestFlight uploads",
                       updatedAt: at(45)),
        ]
        if long {
            sets.insert(SecretSet(name: Self.longSet, hosts: ["work-mbp", "trash-can-01"], hostUse: []), at: 0)
            sets.append(SecretSet(name: "\(Self.longSet)-retired", hosts: ["work-mbp", "trash-can-01"], hostUse: []))
            secrets.insert(SecretInfo(set: Self.longSet, name: "COINGATE_MERCHANT_WEBHOOK_SIGNING_SECRET_V2",
                                      description: "Verifies the signature on every payment webhook the merchant API receives from CoinGate in production",
                                      updatedAt: at(60 * 24 * 40)), at: 0)
        }
        var audit = empty ? [] : [
            SecretAccess(id: 3, at: at(4), hostId: "work-mbp", sessionId: "01JD8ZK3", purpose: nil, set: "prod",
                         name: "STRIPE_API_KEY"),
            SecretAccess(id: 2, at: at(52), hostId: "work-mbp", sessionId: nil, purpose: "mcp:stripe", set: "prod",
                         name: "STRIPE_API_KEY"),
            SecretAccess(id: 1, at: at(60 * 5), hostId: "work-mbp", sessionId: "01JD7QW1", purpose: nil, set: "prod",
                         name: "ASC_PRIVATE_KEY"),
        ]
        if long {
            audit.insert(SecretAccess(id: 4, at: at(1), hostId: "trash-can-01", sessionId: "01JD9ABCDEFGHJKMNPQRSTVWXYZ",
                                      purpose: nil, set: Self.longSet, name: "COINGATE_MERCHANT_WEBHOOK_SIGNING_SECRET_V2"),
                         at: 0)
        }
        return HubSecrets(hub: "h-hub") { command in
            switch command {
            case .listSecrets: .secrets(sets: sets, secrets: secrets)
            case .listSecretAudit: .secretAudit(entries: audit)
            default: .applied
            }
        }
    }

    private static let longSet = "coingate-merchant-production-eu-west-1"

    /// The fleet; with `long`, the hub and its machines carry names as long as people give them.
    private func fleet(long: Bool = false) throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        var machines = hubLoginFleetMachines()
        if let hub = machines.firstIndex(where: { $0.hostId == "h-hub" }) {
            machines[hub].fingerprint = "ab12"
            if long {
                machines[hub].name = "home-hub-in-the-basement-closet-rack-2"
                for index in machines[hub].hosts.indices {
                    machines[hub].hosts[index].hostName += "-build-runner-for-the-payments-team"
                }
            }
        }
        if long, let mbp = machines.firstIndex(where: { $0.hostId == "work-mbp" }) {
            machines[mbp].name = "tomas-work-macbook-pro-16-inch-2024"
        }
        fleet.setMachinesForTesting(machines)
        return fleet
    }

    private func shoot(_ content: some View, scheme: ColorScheme, width: CGFloat, height: CGFloat,
                       named name: String) async throws {
        let root = content.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(Theme.canvas)
            .environment(\.colorScheme, scheme)
            .environment(\.forcedColorScheme, nil)
            .environment(\.touchLayout, width < 500)
        let host = NSHostingView(rootView: root)
        host.appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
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
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }
}
#endif
