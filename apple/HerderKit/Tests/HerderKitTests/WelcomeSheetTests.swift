#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Welcome on the Mac, as a fresh Mac with no machines shows it, in a real titled window: "I
/// already use herder" opens Add a machine over it, with its content laid out, and copying a
/// `herder://fleet` link there opens Join; "Get started" goes on to the name. 0.28.0's sheet
/// dimmed the window and showed nothing. Attaches each sheet over Welcome; with
/// `HERDER_SCREENSHOT_DIR` set, also writes them there.
@MainActor @Suite(.serialized) struct WelcomeSheetTests {
    @Test func iAlreadyUseHerderOpensAddAMachine() async throws {
        let shown = try await Shown(FleetView(fleet: try emptyFleet()))
        defer { shown.close() }
        try await shown.press("welcome-existing")
        let sheet = try await shown.sheet()
        try shown.expectLaidOut(sheet, containing: "pairing-link")
        try shown.shoot(sheet, named: "mac-welcome-add-machine.png")
    }

    @Test func getStartedAsksForTheName() async throws {
        let shown = try await Shown(FleetView(fleet: try emptyFleet()))
        defer { shown.close() }
        try await shown.press("welcome-new")
        #expect(await shown.waits { shown.element("welcome-name", in: shown.window) != nil },
                "Get started did not ask for the name")
        #expect(shown.window.attachedSheet == nil)
    }

    /// The owner's next step: on Add a machine, copying another device's `herder://fleet` link
    /// opens Join in its place, as the Mac watches the clipboard there.
    @Test func aCopiedFleetLinkOpensJoin() async throws {
        let link = FleetLink(person: FleetPerson(name: "alice", passkeys: ["Y3JlZC0x"]), machines: [
            FleetMachine(hosts: ["127.0.0.1:1"], fingerprint: String(repeating: "ab", count: 32), name: "devbox"),
        ])
        let shown = try await Shown(FleetView(fleet: try emptyFleet()))
        defer { shown.close() }
        try await shown.press("welcome-existing")
        let addMachine = try await shown.sheet()
        let kept = Clipboard.string
        defer { Clipboard.string = kept }
        Clipboard.string = fleetLinkToString(link: link)
        #expect(await shown.waits { shown.window.attachedSheet.map { $0 !== addMachine } ?? false },
                "the copied link did not open Join")
        let join = try await shown.sheet()
        try shown.expectLaidOut(join, containing: nil)
        try shown.shoot(join, named: "mac-welcome-join.png")
    }

    private func emptyFleet() throws -> Fleet {
        Fleet(client: try Client.open(configDir: temporaryProfile().path, client: "mac"))
    }
}

/// A view in a titled window on screen, as the app's.
@MainActor private final class Shown {
    let window: NSWindow
    let host: NSView

    init(_ view: some View) async throws {
        _ = NSApplication.shared
        let host = NSHostingView(rootView: view.preferredColorScheme(.dark))
        let window = NSWindow(contentRect: NSRect(x: 80, y: 80, width: 1100, height: 760),
                              styleMask: [.titled, .closable, .resizable, .miniaturizable],
                              backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: .darkAqua)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.makeKeyAndOrderFront(nil)
        self.window = window
        self.host = host
        #expect(await waits { self.element("welcome-existing", in: window) != nil }, "no Welcome")
    }

    func close() {
        if let sheet = window.attachedSheet { window.endSheet(sheet) }
        window.orderOut(nil)
    }

    /// Runs the main run loop until `condition` holds, for up to `seconds`: a sheet comes up
    /// with AppKit's animation.
    func waits(_ seconds: Double = 20, _ condition: () -> Bool) async -> Bool {
        let deadline = Date().addingTimeInterval(seconds)
        while Date() < deadline {
            host.layoutSubtreeIfNeeded()
            if condition() { return true }
            spin()
            await Task.yield()
        }
        return condition()
    }

    /// Turns the main run loop for 50 ms, as AppKit's sheet animation needs. Synchronous:
    /// `run(until:)` is unavailable from async code itself.
    private func spin() {
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
    }

    func press(_ identifier: String) async throws {
        let button = try #require(element(identifier, in: window), "no \(identifier)")
        #expect(button.accessibilityPerformPress(), "\(identifier) did not press")
    }

    /// The window's sheet, once it is up.
    func sheet() async throws -> NSWindow {
        #expect(await waits { window.attachedSheet != nil }, "no sheet came up")
        let sheet = try #require(window.attachedSheet)
        // Its animation in.
        _ = await waits(1) { false }
        return sheet
    }

    /// The sheet has a size, inside the window, and draws its content: `identifier` when given.
    func expectLaidOut(_ sheet: NSWindow, containing identifier: String?) throws {
        let content = try #require(sheet.contentView)
        content.layoutSubtreeIfNeeded()
        let size = sheet.frame.size
        #expect(size.width >= 400 && size.height >= 240, "the sheet is \(size)")
        #expect(content.bounds.width >= 400 && content.bounds.height >= 240, "its content is \(content.bounds.size)")
        #expect(size.height <= window.frame.height + 1, "the sheet is \(size), taller than the window")
        if let identifier {
            #expect(element(identifier, in: content) != nil, "the sheet shows no \(identifier)")
        }
        #expect(element("Close", in: content, label: true) != nil, "the sheet shows no Close button")
    }

    /// Draws the window with `sheet` over it, as the Mac shows it, below the title bar.
    func shoot(_ sheet: NSWindow, named name: String) throws {
        let back = try image(of: host)
        let front = try image(of: try #require(sheet.contentView))
        let canvas = NSImage(size: host.bounds.size)
        canvas.lockFocus()
        back.draw(in: host.bounds)
        let frame = NSRect(x: (host.bounds.width - front.size.width) / 2,
                           y: host.bounds.height - front.size.height,
                           width: front.size.width, height: front.size.height)
        front.draw(in: frame)
        canvas.unlockFocus()
        let tiff = try #require(canvas.tiffRepresentation)
        let png = try #require(NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:]))
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }

    private func image(of view: NSView) throws -> NSImage {
        let rep = try #require(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: rep)
        let image = NSImage(size: view.bounds.size)
        image.addRepresentation(rep)
        return image
    }

    func element(_ identifier: String, in window: NSWindow) -> NSAccessibilityProtocol? {
        window.contentView.flatMap { element(identifier, in: $0) }
    }

    /// The accessibility element with `identifier`, or with that label, in `root`'s tree.
    func element(_ identifier: String, in root: Any, label: Bool = false, depth: Int = 0) -> NSAccessibilityProtocol? {
        guard depth < 60, let node = root as? NSAccessibilityProtocol else { return nil }
        if node.accessibilityIdentifier() == identifier || (label && node.accessibilityLabel() == identifier) {
            return node
        }
        for child in node.accessibilityChildren() ?? [] {
            if let found = element(identifier, in: child, label: label, depth: depth + 1) { return found }
        }
        return nil
    }
}
#endif
