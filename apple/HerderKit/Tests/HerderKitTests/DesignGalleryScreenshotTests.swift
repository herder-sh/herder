#if os(macOS)
import AppKit
import Foundation
@testable import HerderKit
import SwiftUI
import Testing

/// Draws `DesignGallery`, every token and component of the design system, in light and dark
/// at a Mac window's width and an iPhone's, and attaches each; with `HERDER_SCREENSHOT_DIR`
/// set, also writes them there as `design-gallery-<device>-<appearance>.png`, and its stress
/// version, the longest names it must survive, as `design-gallery-stress-<device>-<appearance>.png`.
/// Drawn in a window, as its text fields and menus are AppKit's, which `ImageRenderer` leaves out.
@MainActor struct DesignGalleryScreenshotTests {
    @Test(arguments: [("mac", 1100.0), ("iphone", 393.0)], ["light", "dark"])
    func drawsTheGallery(device: (String, Double), appearance: String) throws {
        try draw(device: device, appearance: appearance, stress: false)
    }

    @Test(arguments: [("mac", 1100.0), ("iphone", 393.0)], ["light", "dark"])
    func drawsTheGalleryWithItsLongestNames(device: (String, Double), appearance: String) throws {
        try draw(device: device, appearance: appearance, stress: true)
    }

    private func draw(device: (String, Double), appearance: String, stress: Bool) throws {
        let (name, width) = device
        let dark = appearance == "dark"
        let root = DesignGallery(compact: name == "iphone", stress: stress)
            .frame(width: width)
            .environment(\.colorScheme, dark ? .dark : .light)
            .environment(\.forcedColorScheme, nil)
            .environment(\.touchLayout, name == "iphone")
        let view = NSHostingView(rootView: root)
        let height = view.fittingSize.height
        #expect(height > 1500)
        view.frame = CGRect(x: 0, y: 0, width: width, height: height)
        let window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        window.contentView = view
        view.layoutSubtreeIfNeeded()
        let rep = try #require(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        let file = "design-gallery-\(stress ? "stress-" : "")\(name)-\(appearance).png"
        Attachment.record(png, named: file)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(file))
        }
    }
}
#endif
