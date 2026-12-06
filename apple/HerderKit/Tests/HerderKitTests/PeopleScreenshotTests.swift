#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws People on the demo directory, in the dark and light appearances: the list as a page
/// shows it, at the Mac's width and the iPhone's, and a teammate's sheet. Attaches each; with
/// `HERDER_SCREENSHOT_DIR` set, also writes them there as `people-<screen>-<platform>-<scheme>.png`.
@MainActor @Suite(.serialized) struct PeopleScreenshotTests {
    private let now = Timestamp.date("2026-10-29T12:00:00Z")!

    nonisolated static let cases: [(Double, String, ColorScheme)] = [
        (640, "mac", .dark), (640, "mac", .light), (390, "iphone", .dark), (390, "iphone", .light),
    ]

    @Test(arguments: cases)
    func drawsTheList(width: Double, platform: String, scheme: ColorScheme) async throws {
        let directory = Directory.demo(now: now)
        let list = PeopleView(directory: directory, setRole: { _, _, _ in }, show: { _ in }, invite: {})
            .padding(.horizontal, 20).padding(.vertical, 24)
        try await shoot(list, width: width, height: 620, scheme: scheme, layer: .canvas,
                        named: "people-list-\(platform)-\(Self.name(scheme)).png")
    }

    @Test(arguments: cases)
    func drawsATeammatesSheet(width: Double, platform: String, scheme: ColorScheme) async throws {
        let directory = Directory.demo(now: now)
        for (index, person) in directory.teammates.enumerated() {
            let sheet = PersonSheet(directory: directory, person: person, setRole: { _, _ in }, signOut: { _ in }, itsMe: {})
            try await shoot(sheet, width: width, height: 820, scheme: scheme, layer: .sheet,
                            named: "people-person\(index)-\(platform)-\(Self.name(scheme)).png")
        }
    }

    nonisolated private static func name(_ scheme: ColorScheme) -> String { scheme == .dark ? "dark" : "light" }

    private func shoot(_ content: some View, width: Double, height: Double, scheme: ColorScheme, layer: Layer,
                       named name: String) async throws {
        let view = content
            .frame(width: width, height: height, alignment: .topLeading)
            .layer(layer)
            .environment(\.colorScheme, scheme)
        let host = NSHostingView(rootView: view)
        host.appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
        host.frame = NSRect(origin: .zero, size: CGSize(width: width, height: height))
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
