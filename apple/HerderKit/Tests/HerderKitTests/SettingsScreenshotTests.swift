#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws the settings screens (DS.17) in dark and light, at the Mac's width and the iPhone's:
/// the You page as the app lays it out, with Diagnostics under it; two passkeys kept in the same
/// place; a passkey's sheet; the first-launch diagnostics question; and a project's settings.
/// Attaches each; with `HERDER_SCREENSHOT_DIR` set, also writes them there as `settings-*.png`.
@MainActor struct SettingsScreenshotTests {
    private let now = Timestamp.date("2026-11-12T12:00:00Z")!
    nonisolated static let widths = [("mac", 720.0), ("iphone", 390.0)]
    nonisolated static let schemes = ["dark", "light"]

    @Test(arguments: widths, schemes)
    func drawsTheYouPage(width: (name: String, points: Double), scheme: String) async throws {
        let you = You.demo(now: now)
        try await shoot(youPage(you), width: width.points, scheme: scheme,
                        named: "settings-you-\(width.name)-\(scheme).png")
    }

    /// Two passkeys in Apple Passwords: each row must still say which one it is.
    @Test func drawsTwoPasskeysInTheSamePlace() async throws {
        var you = You.demo(now: now)
        let second = PasskeyKey(credentialId: "Zt4mW8pQ1rK6yH3n", publicKey: "{}",
                                aaguid: "fbfc3007-154e-4ecc-8c0b-6e020557d7bd", addedAt: "2026-11-30T09:00:00Z")
        you.passkeys[1] = You.Passkey(key: second, machines: you.columns)
        try await shoot(youPage(you), width: 390, scheme: "dark", named: "settings-you-same-store-iphone-dark.png")
    }

    /// Long names everywhere, at the iPhone's width: a long person, a passkey kept in Google
    /// Password Manager that this device uses and only 3 of 5 machines know, and a terminal on a
    /// long host. Nothing may wrap under its neighbour or push a badge off the row.
    @Test(arguments: schemes)
    func drawsTheYouPageWithLongNames(scheme: String) async throws {
        var you = You.demo(now: now)
        you.person = Directory.Person(id: you.person.id, name: "Maximilian Featherstonehaugh-Worthington",
                                      roles: you.person.roles)
        let google = PasskeyKey(credentialId: "Gm7vQ2xR9tL4wK8pZ3", publicKey: "{}",
                                aaguid: "ea9b8d66-4d01-1d21-3ce4-b6b48cb575d4", addedAt: "2026-11-30T09:00:00Z")
        you.passkeys[0] = You.Passkey(key: google, machines: Array(you.columns.prefix(3)), thisDevice: true)
        you.devices[2].host = "build-runner-eu-west-1-very-long-hostname"
        try await shoot(youPage(you), width: 390, scheme: scheme, named: "settings-you-long-iphone-\(scheme).png")
    }

    @Test(arguments: schemes)
    func drawsAPasskeysSheet(scheme: String) async throws {
        let you = You.demo(now: now)
        try await shoot(PasskeyDetails(you: you, passkey: you.passkeys[1]) {}.frame(height: 560),
                        width: 480, scheme: scheme, layer: .sheet, named: "settings-passkey-sheet-\(scheme).png")
    }

    @Test(arguments: schemes)
    func drawsTheDiagnosticsQuestion(scheme: String) async throws {
        try await shoot(DiagnosticsAsk { _ in }, width: 520, scheme: scheme,
                        named: "settings-diagnostics-ask-\(scheme).png")
    }

    /// At the Mac's width only: hosted on the Mac, the page keeps the index the iPhone drops.
    @Test(arguments: schemes)
    func drawsAProjectsSettings(scheme: String) async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CocoaError(.fileWriteUnknown)
        }
        let id = "github.com/acme/herder"
        let remote = "git@github.com:acme/herder.git"
        func herder(_ path: String) -> Project {
            Project(projectId: id, name: "herder", paths: [path], remote: remote, defaultPermissionMode: .autoEdit,
                    defaultAccount: nil, setupCommand: "make bootstrap")
        }
        var work = machine("w", name: "work-mbp", sessions: ["01A", "01B", "01C"], projects: [herder("~/Projects/herder")],
                           accounts: [Account(accountId: "work", provider: "claude", label: "work", configDir: nil,
                                              email: nil, usage: [])])
        for index in work.sessions.indices { work.sessions[index].projectId = id }
        let server = machine("t", name: "trash-can-01", sessions: [], projects: [herder("~/src/herder")])
        fleet.setMachinesForTesting([work, server, machine("d", name: "draugelis", sessions: [])])
        let group = try #require(fleet.lists.projects.first { $0.projectId == id })
        let page = ProjectSettingsPage(fleet: fleet, projectId: group.id).frame(height: 1100)
        try await shoot(page, width: 1040, scheme: scheme, fits: false, named: "settings-project-mac-\(scheme).png")
    }

    @Test(arguments: ["login", "endpoint"], schemes)
    func drawsAddingAnAccount(kind: String, scheme: String) async throws {
        let endpoint = kind == "endpoint"
        try await shoot(AddEndpointPreview(kind: endpoint ? .endpoint : .login).frame(height: endpoint ? 1000 : 640),
                        width: 560, scheme: scheme, layer: .sheet, fits: false,
                        named: "settings-add-account-\(kind)-\(scheme).png")
    }

    /// The You page as `YouPage` lays it out, on a fleet-free You.
    private func youPage(_ you: You) -> some View {
        let defaults = UserDefaults(suiteName: "settings-screenshots-\(UUID().uuidString)") ?? .standard
        return VStack(alignment: .leading, spacing: 22) {
            YouHeader(you: you)
            YouSections(you: you, open: { _ in }, addPasskey: {}, signOut: { _ in }, addDevice: {}, recovery: {}, now: now)
            ThisAppSection(diagnostics: DiagnosticsSwitch(defaults: defaults, keys: (nil, nil), share: { _ in }))
        }
        .padding(.horizontal, Theme.margin)
        .padding(.bottom, 24)
    }

    private func shoot(_ content: some View, width: Double, scheme: String, layer: Layer = .canvas, fits: Bool = true,
                       named name: String) async throws {
        let light = scheme == "light"
        let view = content
            .frame(width: width, alignment: .topLeading)
            .fixedSize(horizontal: false, vertical: fits)
            .layer(layer)
            .environment(\.colorScheme, light ? .light : .dark)
            .environment(\.forcedColorScheme, nil)
            .environment(\.touchLayout, width < 500)
        let host = NSHostingView(rootView: view)
        host.appearance = NSAppearance(named: light ? .aqua : .darkAqua)
        host.frame = NSRect(origin: .zero, size: host.fittingSize)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<5 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        host.frame = NSRect(origin: .zero, size: host.fittingSize)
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
