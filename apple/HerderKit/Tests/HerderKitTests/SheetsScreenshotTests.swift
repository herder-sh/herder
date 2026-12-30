#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws the generic sheets and the artifact screens in dark and light, at the Mac's width and
/// an iPhone's: the new-session palette, the Add project form, a sheet built from the shared
/// sheet parts, the artifact cards of every kind and state, the artifact viewer on a text and an
/// unknown file, and a machine's address rows and link quality. Attaches each; with
/// `HERDER_SCREENSHOT_DIR` set, also writes them there as `sheets-<screen>-<scheme>.png`.
@MainActor @Suite(.serialized) struct SheetsScreenshotTests {
    nonisolated static let schemes: [ColorScheme] = [.dark, .light]

    @Test(arguments: [(ColorScheme.dark, 520.0), (.light, 520.0), (.dark, 390.0)])
    func drawsTheNewSessionPalette(scheme: ColorScheme, width: Double) async throws {
        let fleet = try sampleFleet()
        try await shoot(ProjectPicker(fleet: fleet, newProject: false) { _ in }, width: width,
                        named: "project-picker-\(width > 500 ? "mac" : "iphone")", scheme: scheme)
    }

    @Test(arguments: [(ColorScheme.dark, 560.0), (.light, 560.0), (.dark, 390.0)])
    func drawsAddProject(scheme: ColorScheme, width: Double) async throws {
        let fleet = try sampleFleet()
        try await shoot(ProjectPicker(fleet: fleet, newProject: true) { _ in }, width: width,
                        named: "add-project-\(width > 500 ? "mac" : "iphone")", scheme: scheme)
    }

    @Test(arguments: schemes) func drawsASheetOfTheSharedParts(scheme: ColorScheme) async throws {
        try await shoot(PartsSheet(), width: 560, named: "scaffold", scheme: scheme)
    }

    @Test(arguments: [(ColorScheme.dark, 720.0), (.light, 720.0), (.dark, 390.0), (.light, 390.0)])
    func drawsEveryArtifactCard(scheme: ColorScheme, width: Double) async throws {
        let (fleet, key) = try artifactFleet()
        let cards = VStack(spacing: 16) {
            ForEach(fleet.artifacts(of: key)) { ArtifactBlock(artifact: $0, versions: fleet.versions(of: $0, in: key), fleet: fleet, key: key) }
        }
        .padding(16)
        try await shoot(cards, width: width, named: "artifact-cards-\(width > 500 ? "mac" : "iphone")", scheme: scheme,
                        layer: .canvas)
    }

    @Test(arguments: [(ColorScheme.dark, UInt64(2)), (.light, 2), (.dark, 4), (.dark, 99)])
    func drawsTheViewer(scheme: ColorScheme, start: UInt64) async throws {
        let (fleet, key) = try artifactFleet()
        let name = start == 2 ? "viewer-text" : start == 4 ? "viewer-file" : "viewer-gone"
        try await shoot(ArtifactViewer(fleet: fleet, key: key, start: start), width: 900, height: 560,
                        named: name, scheme: scheme, titled: true)
    }

    @Test(arguments: [(ColorScheme.dark, 560.0), (.light, 560.0), (.dark, 390.0)])
    func drawsAddressesAndLinkQuality(scheme: ColorScheme, width: Double) async throws {
        let quality = ConnectionQuality(connectedSince: nil, reconnects: 1, lastRttMs: 44, averageRttMs: 182,
                                        minRttMs: 31, maxRttMs: 640, missedPongs: 0)
        let trips = (0..<40).map { RoundTrip(at: .now.addingTimeInterval(Double($0 - 40) * 10),
                                             milliseconds: UInt32([38, 44, 52, 180, 41, 640, 47, 39][$0 % 8])) }
        let view = VStack(alignment: .leading, spacing: 14) {
            AddressRow(index: 0, address: "devbox.tail1234.ts.net:7447", count: 3, status: .inUse, busy: false,
                       connect: {}, move: { _ in }, remove: {})
            AddressRow(index: 1, address: "192.168.1.20:7447", count: 3, status: .connecting, busy: true,
                       connect: {}, move: { _ in }, remove: {})
            AddressRow(index: 2, address: "studio via hub ops-hub-eu-west-1.herder.example.com:7447", count: 3,
                       status: .failed("Connection refused: nothing listens on 7447"), busy: false,
                       connect: {}, move: { _ in }, remove: {})
            Divider()
            LinkQualityView(quality: quality, roundTrips: trips)
        }
        .padding(20)
        try await shoot(view, width: width, named: "addresses-\(width > 500 ? "mac" : "iphone")", scheme: scheme,
                        layer: .canvas)
    }

    // MARK: - Samples

    /// Two machines, one with a long name, with four projects between them, one with a long
    /// name: the rows must cut them, not wrap or push their machines off.
    private func sampleFleet() throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        func project(_ id: String, _ name: String) -> Project {
            Project(projectId: id, name: name, paths: [], defaultPermissionMode: nil, defaultAccount: nil, setupCommand: nil)
        }
        fleet.setMachinesForTesting([
            machine("studio", name: "studio", sessions: [], projects: [
                project("github.com/acme/api", "api"), project("github.com/acme/web", "web"),
            ]),
            machine("devbox", name: "devbox-ubuntu-24-04-build-runner-eu-west", sessions: [], projects: [
                project("github.com/acme/api", "api"), project("github.com/acme/infra", "infra"),
                project("github.com/acme/payments", "payments-reconciliation-service-and-ledger-exports"),
            ]),
        ])
        return fleet
    }

    /// A session that published one artifact of each kind the card draws differently: a
    /// picture with a public link, a text file, a PDF whose link expired, a file nothing renders,
    /// and a page still loading.
    private func artifactFleet() throws -> (Fleet, SessionKey) {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let icon = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().appendingPathComponent("App/Assets.xcassets/AppIcon.appiconset/icon-mac-512.png")
        let png = try Data(contentsOf: icon)
        let code = Data("""
            /// Retries a request with jittered backoff.
            func retry<T>(_ attempts: Int = 3, _ body: () async throws -> T) async throws -> T {
                for attempt in 1..<attempts {
                    do { return try await body() } catch {
                        try await Task.sleep(for: .milliseconds(100 << attempt))
                    }
                }
                return try await body()
            }
            """.utf8)
        let pdf = Self.pdf()
        let zip = Data(repeating: 7, count: 48_200)
        var script = Script("01SHEETS", host: "studio")
        func attachment(_ id: String, _ name: String, _ size: Int) -> Herder.Attachment {
            Herder.Attachment(attachmentId: id, mediaType: "application/octet-stream", size: UInt64(size), name: name)
        }
        let events = [
            script.event(created()),
            script.event(.artifactPublished(title: "Settings screen, dark, after moving the account rows onto the design system's grouped list", attachment: attachment("01PNG", "settings.png", png.count),
                                            version: nil, url: "https://herder.example.com/a/settings", expiresAt: nil)),
            script.event(.artifactPublished(title: "Retry helper", attachment: attachment("01TXT", "retry.swift", code.count),
                                            version: nil, url: nil, expiresAt: nil)),
            script.event(.artifactPublished(title: "Quarterly report", attachment: attachment("01PDF", "report.pdf", pdf.count),
                                            version: nil, url: "https://herder.example.com/a/report", expiresAt: "2026-01-01T00:00:00Z")),
            script.event(.artifactPublished(title: "Build output", attachment: attachment("01ZIP", "herder-build-output-2026-12-06-linux-x86_64-release.zip", zip.count),
                                            version: nil, url: nil, expiresAt: nil)),
            script.event(.artifactPublished(title: "Invoices mockup", attachment: attachment("01HTM", "invoices.html", 24_000),
                                            version: nil, url: nil, expiresAt: nil)),
        ]
        fleet.applyForTesting(SessionUpdate(events: events, streaming: []), to: script.key)
        fleet.setAttachmentForTesting("01PNG", png)
        fleet.setAttachmentForTesting("01TXT", code)
        fleet.setAttachmentForTesting("01PDF", pdf)
        fleet.setAttachmentForTesting("01ZIP", zip)
        return (fleet, script.key)
    }

    /// A one-page PDF of grey blocks, as a document's page.
    private static func pdf() -> Data {
        let data = NSMutableData()
        var box = CGRect(x: 0, y: 0, width: 612, height: 792)
        guard let consumer = CGDataConsumer(data: data),
              let context = CGContext(consumer: consumer, mediaBox: &box, nil) else { return Data() }
        context.beginPDFPage(nil)
        context.setFillColor(gray: 1, alpha: 1)
        context.fill(box)
        context.setFillColor(gray: 0.2, alpha: 1)
        context.fill(CGRect(x: 60, y: 700, width: 300, height: 28))
        context.setFillColor(gray: 0.75, alpha: 1)
        for line in 0..<14 { context.fill(CGRect(x: 60, y: 640 - line * 22, width: line % 4 == 3 ? 280 : 490, height: 10)) }
        context.endPDFPage()
        context.closePDF()
        return data as Data
    }

    // MARK: - Drawing

    /// Draws `content` `width` wide, at its own height unless `height` is given, on the sheet's
    /// layer or `layer`; `titled` draws it in a window with a title bar and toolbar, as the
    /// viewer's own window has.
    private func shoot(_ content: some View, width: CGFloat, height: CGFloat? = nil, named name: String,
                       scheme: ColorScheme, layer: Layer = .sheet, titled: Bool = false) async throws {
        let appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
        let host = NSHostingView(rootView: content.layer(layer).environment(\.colorScheme, scheme)
            .environment(\.forcedColorScheme, nil))
        host.appearance = appearance
        host.sceneBridgingOptions = titled ? [.toolbars, .title] : []
        host.frame = NSRect(x: 0, y: 0, width: width, height: height ?? 900)
        let window = NSWindow(contentRect: host.frame,
                              styleMask: titled ? [.titled, .closable, .miniaturizable, .resizable] : [.borderless],
                              backing: .buffered, defer: false)
        window.appearance = appearance
        window.toolbarStyle = .unified
        window.contentView = host
        for _ in 0..<8 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        if height == nil {
            host.frame.size.height = min(max(host.fittingSize.height, 120), 1400)
            host.layoutSubtreeIfNeeded()
        }
        // The window's frame view holds the title bar and toolbar; a borderless one holds the content only.
        let view = titled ? (host.superview ?? host) : host
        view.layoutSubtreeIfNeeded()
        let rep = try #require(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        let file = "sheets-\(name)-\(scheme == .dark ? "dark" : "light").png"
        Attachment.record(png, named: file)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(file))
        }
    }
}

/// A sheet built from every shared part: numbered steps, fields, inputs, chips and details.
private struct PartsSheet: View {
    @State private var name = "work"
    @State private var key = ""
    @State private var choice = "claude"

    var body: some View {
        SheetScaffold(title: "Add account", subtitle: "On the machines you pick", height: 620,
                      hint: "Logins run in Activity; this sheet closes.") {
            NumberedStep(number: 1, title: "Pick a provider") {
                ChoiceChips(options: [("claude", "Claude", "Anthropic"), ("codex", "Codex", "OpenAI"),
                                      ("gemini", "Gemini", "Google")], selection: $choice)
            }
            NumberedStep(number: 2, title: "Name it") {
                FormField(label: "Label", help: "Shown beside the account everywhere.") {
                    TextInput(placeholder: "work", text: $name)
                }
                FormField(label: "API key", error: "That key is too short: paste the whole key.") {
                    TextInput(placeholder: "sk-…", text: $key, mono: true, secure: true)
                }
            }
            KeyValueList {
                KeyValueRow("Machine", "studio")
                KeyValueRow("Config dir", "~/.config/herder/accounts/work", mono: true)
            }
        } footer: {
            Spacer()
            ActionButton(title: "Add account", style: .primary) {}.frame(width: 200)
        }
    }
}
#endif
