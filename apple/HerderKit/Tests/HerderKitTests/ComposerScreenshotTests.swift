#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws the composer as a session shows it, in light and dark, at the Mac's transcript width
/// and an iPhone's: empty, with a prompt and attachments, with the skill picker open, running
/// with a queue, and the model menu it opens. Attaches each; with `HERDER_SCREENSHOT_DIR` set,
/// also writes them there as `composer-<state>-<device>-<scheme>.png`.
@MainActor struct ComposerScreenshotTests {
    private static let devices: [(name: String, width: Double)] = [("mac", 760), ("iphone", 390)]
    private static let schemes: [ColorScheme] = [.light, .dark]

    @Test func drawsTheComposer() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("no profile")
            return
        }
        let key = SessionKey(hostId: "h1", sessionId: "s1")
        let queue = [
            QueuedPrompt(promptId: "p1", text: "Then run the UI tests on the iPhone simulator", images: 0, by: "u1",
                         agentMessage: nil),
            QueuedPrompt(promptId: "p2", text: "And update the screenshots in the README", images: 1, files: 1,
                         by: "u1", agentMessage: nil),
        ]
        for scheme in Self.schemes {
            for device in Self.devices {
                let suffix = "\(device.name)-\(scheme == .dark ? "dark" : "light").png"
                try await shoot(composer(), width: device.width, scheme: scheme, named: "composer-empty-\(suffix)")
                try await shoot(composer(text: "Fix the flaky reconnect test [Image #1] and explain the cause",
                                         images: [Self.picture], files: [Self.log]),
                                width: device.width, scheme: scheme, named: "composer-drafted-\(suffix)")
                try await shoot(composer(text: "Review this with $"), width: device.width, scheme: scheme,
                                named: "composer-skills-\(suffix)")
                // Long names: the footer truncates, the model's name gives way last, nothing wraps.
                try await shoot(composer(text: "Check the release notes", machine: "studio-macbook-pro-in-the-office",
                                         account: "a-very-long-account-label@example-company.com",
                                         branch: "herder/fix-the-flaky-reconnect-test-on-slow-links",
                                         current: Self.longModel),
                                width: device.width, scheme: scheme, named: "composer-long-\(suffix)")
                try await shoot(VStack(spacing: 6) {
                    QueueTray(fleet: fleet, key: key, queue: queue, running: true)
                    composer(running: true)
                }, width: device.width, scheme: scheme, named: "composer-running-\(suffix)")
            }
            let menu = ModelMenu(groups: Self.groups, current: Self.current, sections: Self.sections,
                                 choose: { _ in }, dismiss: {})
            try await shoot(menu.fixedSize(), width: nil, scheme: scheme,
                            named: "composer-model-menu-\(scheme == .dark ? "dark" : "light").png")
        }
    }

    private func composer(
        text: String = "", images: [Herder.Image] = [], files: [PromptFile] = [], running: Bool = false,
        machine: String = "trash-can-01", account: String = "work", branch: String = "herder/fix-reconnect",
        current: ModelCatalog.Choice = Self.current
    ) -> some View {
        ComposerBox(
            text: .constant(text), images: .constant(images), files: .constant(files),
            placeholder: "Ask for changes, or describe what to build", models: Self.groups, current: current,
            mode: .autoEdit, running: running, choose: { _ in }, settings: Self.sections, skills: Self.skills,
            setMode: { _ in }, send: {}, stop: {}
        ) {
            FooterMenu(section: Self.sections[1], text: machine)
            FooterMenu(section: Self.sections[0], text: account)
            Spacer()
            Label(branch, systemImage: "arrow.triangle.branch").lineLimit(1).layoutPriority(-1)
        }
        .environment(\.focusesPrompt, false)
    }

    private static let current = ModelCatalog.Choice(provider: "claude", model: "claude-opus-5-5")

    /// A model the catalog does not know, shown by its id.
    private static let longModel = ModelCatalog.Choice(provider: "claude", model: "claude-sonnet-4-5-20250929-preview")

    private static let groups = ModelCatalog.groups(providers: ["claude", "codex"], current: current, used: [:],
                                                    offersDefault: false)

    private static let sections: [SettingsSection] = {
        let accounts = [
            Account(accountId: "work", provider: "claude", label: "work", configDir: nil, email: "dev@example.com",
                    usage: [UsageWindow(window: "5h", usedPercent: 38, resetsAt: nil)]),
            Account(accountId: "ops", provider: "claude", label: "ops", configDir: nil, email: "ops@example.com",
                    usage: [UsageWindow(window: "5h", usedPercent: 92, resetsAt: nil)], fallback: true),
            Account(accountId: "codex", provider: "codex", label: "codex", configDir: nil, email: nil, usage: []),
            Account(accountId: "long", provider: "claude", label: "a-very-long-account-label",
                    configDir: nil, email: "someone.with.a.long.name@example-company.com",
                    usage: [UsageWindow(window: "week", usedPercent: 12, resetsAt: nil)]),
        ]
        return [
            SettingsSection(kind: .account, options: SettingsOption.accounts(accounts, current: "work"),
                            hint: "Another provider’s starts on its default model", choose: { _ in }),
            SettingsSection(kind: .machine, options: [
                SettingsOption(id: "h1", title: "trash-can-01", current: true),
                SettingsOption(id: "h2", title: "Studio MacBook Pro"),
                SettingsOption(id: "h3", title: "build-box", detail: "Offline", unavailable: "Offline"),
            ], choose: { _ in }),
        ]
    }()

    private static let skills = [
        SessionSkill(name: "code-review", description: "Review the diff for correctness bugs", source: .library,
                     path: nil),
        SessionSkill(name: "release", description: "Cut a release and write the notes", source: .project,
                     path: ".claude/skills/release"),
        SessionSkill(name: "screenshots", description: "Render the app's screens on CI", source: .account,
                     path: nil),
    ]

    private static let log = PromptFile(name: "reconnect-test.log", data: Data(repeating: 0x61, count: 48_000))

    /// A small gradient, standing in for a pasted screenshot.
    private static let picture: Herder.Image = {
        let image = NSImage(size: NSSize(width: 160, height: 100), flipped: false) { rect in
            NSGradient(starting: .systemTeal, ending: .systemIndigo)?.draw(in: rect, angle: 30)
            return true
        }
        let tiff = image.tiffRepresentation ?? Data()
        let png = NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:]) ?? Data()
        return Herder.Image(mediaType: "image/png", data: png)
    }()

    private func shoot(_ content: some View, width: Double?, scheme: ColorScheme, named name: String) async throws {
        let view = content
            .frame(width: width.map { CGFloat($0) - 32 }, alignment: .topLeading)
            .padding(16)
            .fixedSize(horizontal: width == nil, vertical: true)
            .layer(.canvas)
            .environment(\.colorScheme, scheme)
            .environment(\.forcedColorScheme, nil)
            .environment(\.touchLayout, width == 390)
        let host = NSHostingView(rootView: view)
        host.appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
        host.frame = NSRect(origin: .zero, size: host.fittingSize)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<3 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(50))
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
