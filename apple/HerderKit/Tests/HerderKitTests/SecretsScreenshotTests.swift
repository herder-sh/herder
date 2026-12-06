#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws the hub's Secrets tab (with sets, and with none), a machine's Backup and Secrets
/// sections (linked to a hub, and linked to none), and an agent's store-secret ask, at a Mac's
/// and an iPhone's width, dark and light. Attaches each; with `HERDER_SCREENSHOT_DIR` set, also
/// writes them there as `secrets-<state>-<device>-<scheme>.png`.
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
                            SecretsSection(fleet: fleet, machine: machine, sheet: .constant(nil))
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
                let view = SecretStoreAsk(fleet: try fleet(), hostId: "work-mbp", secret: secret, picked: .constant(nil))
                    .padding(16)
                    .frame(maxWidth: 560, alignment: .leading)
                    .padding(20)
                try await shoot(view, scheme: scheme, width: width, height: 260,
                                named: "secrets-store-ask-\(device)-\(name).png")
            }
        }
    }

    /// A hub with two sets: `prod` granted to work-mbp with two secrets, `staging` granted to
    /// none and empty; and three recent fetches. Or none of that.
    private static func hubSecrets(empty: Bool) -> HubSecrets {
        let now = Date.now
        func at(_ minutes: Double) -> String { now.addingTimeInterval(-minutes * 60).formatted(.iso8601) }
        let sets = empty ? [] : [
            SecretSet(name: "prod", hosts: ["work-mbp"], hostUse: []),
            SecretSet(name: "staging", hosts: [], hostUse: []),
        ]
        let secrets = empty ? [] : [
            SecretInfo(set: "prod", name: "STRIPE_API_KEY", description: "Charges customers in the checkout service",
                       updatedAt: at(60 * 24 * 3)),
            SecretInfo(set: "prod", name: "ASC_PRIVATE_KEY", description: "App Store Connect API key for TestFlight uploads",
                       updatedAt: at(45)),
        ]
        let audit = empty ? [] : [
            SecretAccess(id: 3, at: at(4), hostId: "work-mbp", sessionId: "01JD8ZK3", purpose: nil, set: "prod",
                         name: "STRIPE_API_KEY"),
            SecretAccess(id: 2, at: at(52), hostId: "work-mbp", sessionId: nil, purpose: "mcp:stripe", set: "prod",
                         name: "STRIPE_API_KEY"),
            SecretAccess(id: 1, at: at(60 * 5), hostId: "work-mbp", sessionId: "01JD7QW1", purpose: nil, set: "prod",
                         name: "ASC_PRIVATE_KEY"),
        ]
        return HubSecrets(hub: "h-hub") { command in
            switch command {
            case .listSecrets: .secrets(sets: sets, secrets: secrets)
            case .listSecretAudit: .secretAudit(entries: audit)
            default: .applied
            }
        }
    }

    private func fleet() throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        var machines = hubLoginFleetMachines()
        if let hub = machines.firstIndex(where: { $0.hostId == "h-hub" }) {
            machines[hub].fingerprint = "ab12"
        }
        fleet.setMachinesForTesting(machines)
        return fleet
    }

    private func shoot(_ content: some View, scheme: ColorScheme, width: CGFloat, height: CGFloat,
                       named name: String) async throws {
        let root = content.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(Theme.canvas).environment(\.colorScheme, scheme)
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
