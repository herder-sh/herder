#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing
import WebKit

/// Draws artifacts as the transcript shows them, under a line of the agent's reply, in the
/// transcript's reading column: a wide composite screenshot, a tall one, a small one, an HTML
/// page, an artifact published three times, and a picture that can't be read. Each at the Mac's
/// and the iPhone's width, in light and dark; then the viewer on an earlier version, toolbar and
/// all, and a picture zoomed to actual size. Attaches each; with `HERDER_SCREENSHOT_DIR` set,
/// also writes them there as `artifact-inline-<state>-<device>-<appearance>.png` and
/// `artifact-viewer-*.png`.
///
/// Drawn with `cacheDisplay`, which needs no screen recording permission; a page's web view,
/// which that leaves out, is drawn in from WebKit's own snapshot.
@MainActor @Suite(.serialized) struct ArtifactInlineScreenshotTests {
    enum State: String, CaseIterable {
        case wide, tall, small, page, versions, unreadable
    }

    @Test(arguments: State.allCases)
    func drawsTheArtifactInline(state: State) async throws {
        let (fleet, key) = try Self.sampleFleet()
        let all = fleet.artifacts(of: key)
        let shown: [Artifact] = switch state {
        case .wide: [all[0]]
        case .tall: [all[1]]
        case .small: [all[2]]
        case .page: [all[3]]
        case .versions: Array(all[4...6])
        case .unreadable: [all[7]]
        }
        let reply: String = switch state {
        case .wide: "Here are the three screens side by side: desktop, phone and sign-up."
        case .tall: "The whole settings page, top to bottom."
        case .small: "The new app icon at its real size."
        case .page: "The invoices list as a page you can scroll."
        case .versions: "I tightened the spacing and moved the plan picker up; here's the third pass."
        case .unreadable: "The chart, as a PNG."
        }
        for (device, width) in [("mac", CGFloat(680 + 48)), ("iphone", 390)] {
            for scheme in [ColorScheme.light, .dark] {
                let column = VStack(alignment: .leading, spacing: Space.p16) {
                    MarkdownText(text: reply, streaming: false)
                    ForEach(shown) { ArtifactBlock(artifact: $0, versions: fleet.versions(of: $0, in: key), fleet: fleet, key: key) }
                }
                .padding(device == "mac" ? 24 : 16)
                .frame(width: width, alignment: .topLeading)
                .background(Theme.canvas)
                .environment(\.touchLayout, device == "iphone")
                try await shoot(column, width: width, scheme: scheme,
                                named: "artifact-inline-\(state.rawValue)-\(device)-\(scheme == .dark ? "dark" : "light").png")
            }
        }
    }

    /// The viewer as a window of its own, title bar and toolbar too, opened on the second of
    /// the sign-up screen's three versions: its subtitle says "Version 2 of 3" and its toolbar
    /// has the version menu. In a Mac-sized window and a narrow one.
    @Test func drawsTheViewerOnAnEarlierVersion() async throws {
        let (fleet, key) = try Self.sampleFleet()
        let second = fleet.artifacts(of: key)[5]
        for (device, size) in [("mac", CGSize(width: 1100, height: 720)), ("narrow", CGSize(width: 560, height: 720))] {
            for scheme in [ColorScheme.light, .dark] {
                try await shootWindow(ArtifactViewer(fleet: fleet, key: key, start: second.id), size: size, scheme: scheme,
                                      named: "artifact-viewer-\(device)-\(scheme == .dark ? "dark" : "light").png")
            }
        }
    }

    /// A titled window with `view` in it, drawn whole, its title bar and toolbar with it, from
    /// the window's frame view.
    private func shootWindow(_ view: some View, size: CGSize, scheme: ColorScheme, named name: String) async throws {
        let appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
        let host = NSHostingView(rootView: view.environment(\.colorScheme, scheme).environment(\.forcedColorScheme, nil))
        host.sceneBridgingOptions = [.toolbars, .title]
        host.appearance = appearance
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        window.appearance = appearance
        window.toolbarStyle = .unified
        // The viewer restores its window's frame, kept under "artifact": the last shot's would come back.
        NSWindow.removeFrame(usingName: "artifact")
        window.contentView = host
        window.setFrameOrigin(NSScreen.main?.visibleFrame.origin ?? .zero)
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        for _ in 0..<25 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let frame = try #require(window.contentView?.superview)
        frame.layoutSubtreeIfNeeded()
        let rep = try #require(frame.bitmapImageRepForCachingDisplay(in: frame.bounds))
        frame.cacheDisplay(in: frame.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }

    /// The wide composite's picture zoomed to actual size, as a double-click or ⌘0 leaves it.
    @Test func drawsThePictureZoomedToActualSize() async throws {
        let (fleet, _) = try Self.sampleFleet()
        let data = try #require(fleet.attachments["01WIDE"])
        for (device, size) in [("mac", CGSize(width: 1100, height: 680)), ("iphone", CGSize(width: 390, height: 700))] {
            for scheme in [ColorScheme.light, .dark] {
                let zoomed = ZoomableImage(data: data, request: ZoomRequest(zoom: .scale(1), id: 1), scaled: { _ in })
                    .background(.ground)
                try await shoot(zoomed, width: size.width, height: size.height, scheme: scheme,
                                named: "artifact-viewer-zoomed-\(device)-\(scheme == .dark ? "dark" : "light").png")
            }
        }
    }

    private func shoot(_ view: some View, width: CGFloat, height: CGFloat? = nil, scheme: ColorScheme,
                       named name: String) async throws {
        let appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
        let host = NSHostingView(rootView: view.environment(\.colorScheme, scheme).environment(\.forcedColorScheme, nil))
        host.appearance = appearance
        host.frame = NSRect(x: 0, y: 0, width: width, height: height ?? 1200)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = appearance
        window.contentView = host
        window.setFrameOrigin(NSScreen.main?.visibleFrame.origin ?? .zero)
        window.orderBack(nil)
        defer { window.orderOut(nil) }
        // Pictures decode and pages load, measure and fit.
        for _ in 0..<25 {
            host.layoutSubtreeIfNeeded()
            if height == nil { host.frame.size.height = host.fittingSize.height }
            try await Task.sleep(for: .milliseconds(100))
        }
        host.layoutSubtreeIfNeeded()
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(try await withPages(of: host, on: rep).representation(using: .png, properties: [:]))
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }

    /// `rep` with each page drawn in from its own snapshot.
    private func withPages(of host: NSView, on rep: NSBitmapImageRep) async throws -> NSBitmapImageRep {
        let pages = pages(in: host)
        guard !pages.isEmpty, let image = rep.cgImage else { return rep }
        let scale = CGFloat(image.width) / host.bounds.width
        let context = try #require(CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8,
                                             bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                             bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        for web in pages where !web.isHiddenOrHasHiddenAncestor && web.bounds.width > 0 {
            let page = try await web.takeSnapshot(configuration: nil)
            let frame = web.convert(web.bounds, to: host)
            // The host is flipped; the context's origin is at the bottom.
            let rect = CGRect(x: frame.minX * scale, y: (host.bounds.height - frame.maxY) * scale,
                              width: frame.width * scale, height: frame.height * scale)
            if let cgPage = page.cgImage(forProposedRect: nil, context: nil, hints: nil) {
                context.saveGState()
                context.addPath(CGPath(roundedRect: rect, cornerWidth: Radius.md * scale, cornerHeight: Radius.md * scale,
                                       transform: nil))
                context.clip()
                context.draw(cgPage, in: rect)
                context.restoreGState()
            }
        }
        return NSBitmapImageRep(cgImage: try #require(context.makeImage()))
    }

    private func pages(in view: NSView) -> [WKWebView] {
        if let web = view as? WKWebView { return [web] }
        return view.subviews.flatMap(pages(in:))
    }

    /// A session that published a wide composite, a tall full-page screenshot, a small icon, an
    /// HTML page, then one sign-up screen three times as versions of one artifact.
    static func sampleFleet() throws -> (Fleet, SessionKey) {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        let demo = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("crates/herder-ffi/fixtures/demo")
        let html = try Data(contentsOf: demo.appendingPathComponent("invoices-mockup.html"))
        let files: [(id: String, name: String, title: String, data: Data, version: ArtifactVersion?)] = [
            ("01WIDE", "signup-screens.png", "Sign-up flow: desktop, phone and form",
             try ArtifactFixture.png(ArtifactFixture.Composite(), size: CGSize(width: 2400, height: 820)), nil),
            ("01TALL", "settings-full-page.png", "Settings page, full height",
             try ArtifactFixture.png(ArtifactFixture.TallPage(), size: CGSize(width: 1180, height: 3400)), nil),
            ("01SMALL", "app-icon-128.png", "App icon",
             try ArtifactFixture.png(ArtifactFixture.Icon(), size: CGSize(width: 128, height: 128)), nil),
            ("01HTML", "invoices-mockup.html", "Invoices on the ledger — list (mockup)", html, nil),
            ("01V1", "signup.png", "Sign-up screen", try ArtifactFixture.png(ArtifactFixture.SignUp(pass: 1), size: CGSize(width: 1440, height: 900)),
             ArtifactVersion(artifactId: "art-signup", versionId: "v1", baseVersionId: nil)),
            ("01V2", "signup.png", "Sign-up screen", try ArtifactFixture.png(ArtifactFixture.SignUp(pass: 2), size: CGSize(width: 1440, height: 900)),
             ArtifactVersion(artifactId: "art-signup", versionId: "v2", baseVersionId: "v1")),
            ("01V3", "signup.png", "Sign-up screen", try ArtifactFixture.png(ArtifactFixture.SignUp(pass: 3), size: CGSize(width: 1440, height: 900)),
             ArtifactVersion(artifactId: "art-signup", versionId: "v3", baseVersionId: "v2")),
            // Bytes no picture reader takes: it shows as a file.
            ("01BROKEN", "latency-chart.png", "Latency by region", Data("not a picture".utf8), nil),
        ]
        var script = Script("01INLINE", host: "studio")
        var events = [script.event(created())]
        for file in files {
            let attachment = Attachment(attachmentId: file.id, mediaType: "application/octet-stream",
                                        size: UInt64(file.data.count), name: file.name)
            events.append(script.event(.artifactPublished(title: file.title, attachment: attachment, version: file.version,
                                                          url: "https://krowk.com/a/\(file.id.lowercased())", expiresAt: nil)))
        }
        fleet.applyForTesting(SessionUpdate(events: events, streaming: []), to: script.key)
        for file in files { fleet.setAttachmentForTesting(file.id, file.data) }
        return (fleet, script.key)
    }
}

/// Pictures an agent might publish, drawn rather than kept as files: mock screens in plain
/// blocks, with no text to go stale.
@MainActor enum ArtifactFixture {
    static func png(_ view: some View, size: CGSize) throws -> Data {
        let renderer = ImageRenderer(content: view.frame(width: size.width, height: size.height))
        renderer.scale = 1
        let image = try #require(renderer.cgImage)
        let rep = NSBitmapImageRep(cgImage: image)
        return try #require(rep.representation(using: .png, properties: [:]))
    }

    static let ink = Color(red: 0.11, green: 0.12, blue: 0.15)
    static let line = Color(red: 0.88, green: 0.89, blue: 0.91)
    static let soft = Color(red: 0.95, green: 0.96, blue: 0.97)
    static let brand = Color(red: 0.20, green: 0.42, blue: 0.95)

    static func bar(_ width: CGFloat, _ height: CGFloat = 14, _ color: Color = line) -> some View {
        RoundedRectangle(cornerRadius: height / 2).fill(color).frame(width: width, height: height)
    }

    /// A desktop screen, a phone and a sign-up form side by side on a grey board.
    struct Composite: View {
        var body: some View {
            HStack(alignment: .center, spacing: 60) {
                Desktop().frame(width: 1320, height: 700)
                Phone().frame(width: 340, height: 700)
                SignUp(pass: 3).frame(width: 520, height: 700)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color(red: 0.90, green: 0.91, blue: 0.93))
        }
    }

    struct Desktop: View {
        var body: some View {
            HStack(spacing: 0) {
                VStack(alignment: .leading, spacing: 22) {
                    bar(120, 20, ink)
                    ForEach(0..<7, id: \.self) { bar($0 == 1 ? 180 : 150, 14, $0 == 1 ? brand : line) }
                    Spacer()
                }
                .padding(32).frame(width: 260).frame(maxHeight: .infinity).background(soft)
                VStack(alignment: .leading, spacing: 28) {
                    HStack { bar(320, 28, ink); Spacer(); bar(140, 40, brand) }
                    HStack(spacing: 24) {
                        ForEach(0..<3, id: \.self) { _ in
                            VStack(alignment: .leading, spacing: 16) { bar(100); bar(160, 36, ink); bar(200) }
                                .padding(24).frame(maxWidth: .infinity, alignment: .leading)
                                .background(RoundedRectangle(cornerRadius: 12).stroke(line, lineWidth: 2))
                        }
                    }
                    VStack(spacing: 0) {
                        ForEach(0..<6, id: \.self) { row in
                            HStack(spacing: 40) { bar(220, 14, row == 0 ? ink : line); bar(160); Spacer(); bar(90) }
                                .padding(.vertical, 20)
                            Rectangle().fill(line).frame(height: 2)
                        }
                    }
                    Spacer()
                }
                .padding(40)
            }
            .background(.white)
            .clipShape(.rect(cornerRadius: 16))
        }
    }

    struct Phone: View {
        var body: some View {
            VStack(alignment: .leading, spacing: 20) {
                bar(160, 24, ink)
                RoundedRectangle(cornerRadius: 14).fill(brand.opacity(0.85)).frame(height: 160)
                ForEach(0..<5, id: \.self) { _ in HStack { Circle().fill(line).frame(width: 40); bar(160) } }
                Spacer()
                HStack { ForEach(0..<4, id: \.self) { _ in Circle().fill(line).frame(width: 28); Spacer() } }
            }
            .padding(28)
            .background(.white)
            .clipShape(.rect(cornerRadius: 44))
            .overlay(RoundedRectangle(cornerRadius: 44).stroke(ink, lineWidth: 10))
        }
    }

    /// A sign-up form; each pass tightens it a little.
    struct SignUp: View {
        let pass: Int
        var body: some View {
            VStack(alignment: .leading, spacing: pass == 1 ? 40 : 24) {
                bar(240, 32, ink)
                bar(320)
                ForEach(0..<3, id: \.self) { _ in
                    VStack(alignment: .leading, spacing: 10) {
                        bar(100)
                        RoundedRectangle(cornerRadius: 10).stroke(line, lineWidth: 2).frame(height: 52)
                    }
                }
                if pass >= 2 {
                    HStack(spacing: 12) {
                        ForEach(0..<3, id: \.self) { plan in
                            RoundedRectangle(cornerRadius: 10).stroke(plan == 1 ? brand : line, lineWidth: 3).frame(height: 80)
                        }
                    }
                }
                RoundedRectangle(cornerRadius: 10).fill(pass == 3 ? brand : ink).frame(height: 56)
                Spacer()
            }
            .padding(48)
            .frame(maxWidth: 560)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(.white)
            .clipShape(.rect(cornerRadius: 16))
        }
    }

    /// A settings page captured top to bottom: much taller than wide.
    struct TallPage: View {
        var body: some View {
            VStack(alignment: .leading, spacing: 36) {
                bar(380, 40, ink)
                ForEach(0..<7, id: \.self) { section in
                    VStack(alignment: .leading, spacing: 0) {
                        bar(200, 20, section == 0 ? brand : ink).padding(.bottom, 18)
                        ForEach(0..<4, id: \.self) { _ in
                            HStack { bar(300); Spacer(); RoundedRectangle(cornerRadius: 14).fill(line).frame(width: 52, height: 28) }
                                .padding(.vertical, 22)
                            Rectangle().fill(line).frame(height: 2)
                        }
                    }
                }
                Spacer()
            }
            .padding(60)
            .background(.white)
        }
    }

    struct Icon: View {
        var body: some View {
            RoundedRectangle(cornerRadius: 28)
                .fill(LinearGradient(colors: [brand, Color(red: 0.45, green: 0.30, blue: 0.95)],
                                     startPoint: .topLeading, endPoint: .bottomTrailing))
                .overlay(Circle().fill(.white).frame(width: 48))
        }
    }
}
#endif
