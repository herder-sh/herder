#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws every Hub screen in light and dark, at the Mac's width and at the iPhone's: Hub
/// itself, the hub's page on each of its tabs, its web artifacts, and the Add Login sheet. Attaches each; with
/// `HERDER_SCREENSHOT_DIR` set, also writes them there as `hubds-<screen>-<device>-<scheme>.png`.
@MainActor @Suite(.serialized) struct HubPageScreenshotTests {
    private static let devices: [(name: String, width: CGFloat)] = [("mac", 1040), ("iphone", 393)]
    private static let schemes: [ColorScheme] = [.dark, .light]
    private let now = Timestamp.date("2026-10-29T12:00:00Z")!

    /// A hub with two sets, one granted to both hosts and one to none, and three fetches.
    private func secrets() -> HubSecrets {
        HubSecrets(hub: "h-hub") { command in
            switch command {
            case .listSecrets:
                return .secrets(sets: [SecretSet(name: "prod", hosts: ["work-mbp", "trash-can-01"], hostUse: []),
                                       SecretSet(name: "staging", hosts: [], hostUse: [])],
                                secrets: [
                                    SecretInfo(set: "prod", name: "STRIPE_KEY", description: "Payments in production",
                                               updatedAt: "2026-10-20T08:00:00Z"),
                                    SecretInfo(set: "prod", name: "DEPLOY_PEM", description: "Deploys to the cluster",
                                               updatedAt: "2026-10-28T08:00:00Z"),
                                ])
            case .listSecretAudit:
                return .secretAudit(entries: [
                    SecretAccess(id: 3, at: "2026-10-29T11:40:00Z", hostId: "work-mbp", sessionId: "s-deploy",
                                 purpose: nil, set: "prod", name: "DEPLOY_PEM"),
                    SecretAccess(id: 2, at: "2026-10-29T09:00:00Z", hostId: "trash-can-01", sessionId: nil,
                                 purpose: "deploy", set: "prod", name: "STRIPE_KEY"),
                ])
            default:
                return .applied
            }
        }
    }

    private func fleet() throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        fleet.setMachinesForTesting(hubLoginFleetMachines(now: now))
        return fleet
    }

    @Test(arguments: [HubPage.Tab.overview, .secrets, .logins, .usage])
    func drawsEachTab(_ tab: HubPage.Tab) async throws {
        for device in Self.devices {
            for scheme in Self.schemes {
                let fake = FakeLoginsHub()
                // The incident: a second login under Work's name and email.
                if tab == .logins { fake.logins.append(Self.namesake) }
                let logins = fake.model()
                await logins.reload()
                let usage = FakeUsageHub().model()
                await usage.reload()
                let page = HubPage(fleet: try fleet(), hub: "h-hub", tab: tab, secrets: secrets(), logins: logins,
                                   usage: usage)
                try await shoot(page, width: device.width, height: device.width > 500 ? 760 : 1200, scheme: scheme,
                                named: "hubds-\(tab)-\(device.name)")
            }
        }
    }

    /// Web artifacts, as Integrations opens them: on a bucket, with a check that found the keys
    /// refused.
    @Test func drawsWebArtifacts() async throws {
        for device in Self.devices {
            for scheme in Self.schemes {
                let fakeWeb = FakeWebArtifactsHub()
                let web = fakeWeb.model()
                await web.reload()
                await web.runCheck(fakeWeb.settings)
                let page = WebArtifactsPage(fleet: try fleet(), hub: "h-hub", artifacts: web)
                try await shoot(page, width: device.width, height: device.width > 500 ? 1220 : 1920, scheme: scheme,
                                named: "hubds-web-artifacts-\(device.name)")
            }
        }
    }

    /// Web artifacts the hub's config file manages: the callout, then the settings read-only.
    @Test func drawsWebArtifactsFromTheConfigFile() async throws {
        for device in Self.devices {
            for scheme in Self.schemes {
                let fakeWeb = FakeWebArtifactsHub()
                fakeWeb.deployment = true
                let web = fakeWeb.model()
                await web.reload()
                let page = WebArtifactsPage(fleet: try fleet(), hub: "h-hub", artifacts: web)
                try await shoot(page, width: device.width, height: device.width > 500 ? 1100 : 1800, scheme: scheme,
                                named: "hubds-web-artifacts-config-\(device.name)")
            }
        }
    }

    @Test func drawsHub() async throws {
        for device in Self.devices {
            for scheme in Self.schemes {
                guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
                    throw CancellationError()
                }
                var machines = sampleFleetMachines(now: now)
                for index in machines.indices {
                    machines[index].personId = "p-tomas"
                    machines[index].role = .owner
                }
                machines[0].herderVersion = "0.21.0"
                machines[1].herderVersion = "0.20.0"
                machines[2].connection = .disconnected(error: "no answer in 10s")
                fleet.setMachinesForTesting(machines)
                let people = FleetPeople { hostId, _ in .people(people: HubScreenshotTests.people[hostId] ?? []) }
                await people.reload(machines)
                // On iPhone, Hub sits in a navigation stack, which its Skills and Providers links need.
                let view = NavigationStack {
                    HubView(fleet: fleet, people: people, sheet: .constant(nil), showsSections: device.name == "iphone")
                }
                try await shoot(view, width: device.width, height: device.width > 500 ? 1300 : 1700, scheme: scheme,
                                named: "hubds-hub-\(device.name)")
            }
        }
    }

    /// A second login named and addressed as Work is, as two left under one email were.
    static var namesake: ProviderLogin {
        ProviderLogin(name: "claude-ada@example.com-2.json", provider: "claude", label: "Work", email: "ada@example.com",
                      pin: "work-2", state: .active, until: nil, message: nil)
    }

    @Test func drawsTheLoginRemoval() async throws {
        for device in Self.devices {
            for scheme in Self.schemes {
                let logins = FakeLoginsHub().model()
                await logins.reload()
                let removal = HubPage.removal(of: logins.logins[0], hub: "home-hub") { nil }
                try await shoot(DestructiveConfirmation(action: removal), width: device.width > 500 ? 480 : device.width, height: 760,
                                scheme: scheme, named: "hubds-remove-login-\(device.name)")
            }
        }
    }

    /// Logins with long names and emails, the kind that cut titles and push tags under them.
    static var longLogins: [ProviderLogin] {
        [
            ProviderLogin(name: "claude-platform-engineering-oncall@payments-infrastructure.example.com.json",
                          provider: "claude", label: "Production deploys for the payments platform team",
                          email: "platform-engineering-oncall@payments-infrastructure.example.com", pin: "long-1",
                          state: .coolingDown, until: Date.now.addingTimeInterval(3600).ISO8601Format(),
                          message: "quota exhausted"),
            ProviderLogin(name: "codex-platform-engineering-oncall@payments-infrastructure.example.com.json",
                          provider: "codex", label: "platform-engineering-oncall@payments-infrastructure.example.com",
                          email: "platform-engineering-oncall@payments-infrastructure.example.com", fallback: true,
                          pin: "long-2", state: .needsSignIn, until: nil, message: "unauthorized"),
        ] + sampleProviderLogins()
    }

    /// The Logins and Usage tabs and a removal with those logins, at the iPhone's width.
    @Test func drawsLongNamesAtTheIPhonesWidth() async throws {
        for scheme in Self.schemes {
            for tab in [HubPage.Tab.logins, .usage] {
                let fake = FakeLoginsHub()
                fake.logins = Self.longLogins
                let logins = fake.model()
                await logins.reload()
                let usage = FakeUsageHub().model()
                await usage.reload()
                let page = HubPage(fleet: try fleet(), hub: "h-hub", tab: tab, secrets: secrets(), logins: logins,
                                   usage: usage)
                try await shoot(page, width: 393, height: 1000, scheme: scheme, named: "hubds-long-\(tab)-iphone")
            }
            let fake = FakeLoginsHub()
            fake.logins = Self.longLogins
            let logins = fake.model()
            await logins.reload()
            let removal = HubPage.removal(of: logins.logins[0], hub: "a-hub-with-a-rather-long-name") { nil }
            try await shoot(DestructiveConfirmation(action: removal), width: 393, height: 900, scheme: scheme,
                            named: "hubds-long-remove-login-iphone")
        }
    }

    @Test func drawsTheAddLoginSheet() async throws {
        for scheme in Self.schemes {
            let adder = LoginAdder(logins: FakeLoginsHub().model())
            await adder.start()
            try await shoot(AddProviderLoginSheet(adder: adder, hub: "home-hub"), width: 560, height: 380, scheme: scheme,
                            named: "hubds-add-login-mac")
        }
    }

    private func shoot(_ content: some View, width: CGFloat, height: CGFloat, scheme: ColorScheme,
                       named name: String) async throws {
        // At an iPhone's width, the touch layout the iPhone app takes, as the gallery draws it.
        let root = content.frame(width: width, height: height, alignment: .topLeading)
            .layer(.canvas)
            .environment(\.colorScheme, scheme)
            .environment(\.touchLayout, width < 500)
            .environment(\.forcedColorScheme, nil)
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
        let file = "\(name)-\(scheme == .dark ? "dark" : "light").png"
        Attachment.record(png, named: file)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(file))
        }
    }
}
#endif
