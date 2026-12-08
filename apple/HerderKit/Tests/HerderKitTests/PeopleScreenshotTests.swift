#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws People on the demo directory, in the dark and light appearances, at the Mac's width
/// and the iPhone's: the list as a page shows it, with two teammates named Sam; a teammate's
/// sheet; removing them and signing out a device of theirs; and the banner of a session whose
/// agents act for someone removed. Attaches each; with `HERDER_SCREENSHOT_DIR` set, also writes
/// them there as `people-<screen>-<platform>-<scheme>.png`.
@MainActor @Suite(.serialized) struct PeopleScreenshotTests {
    private let now = Timestamp.date("2026-10-29T12:00:00Z")!

    nonisolated static let cases: [(Double, String, ColorScheme)] = [
        (640, "mac", .dark), (640, "mac", .light), (390, "iphone", .dark), (390, "iphone", .light),
    ]

    @Test(arguments: cases)
    func drawsTheList(width: Double, platform: String, scheme: ColorScheme) async throws {
        var directory = Directory.demo(now: now)
        // A second Sam, as an earlier setup leaves: the rows must still tell them apart.
        directory.teammates.append(Directory.Person(id: "sam-2", name: "Sam", roles: ["mac": .member, "trash": .member,
                                                                                     "draugelis": .member]))
        directory.theirDevices["sam-2"] = [Directory.Device(id: "sam-mac", kind: .mac, lastSeen: now, paired: ["mac": ["s1"]])]
        // A long name, which the iPhone's row keeps whole by moving the role under it.
        directory.teammates.append(Directory.Person(id: "alex-9", name: "Alexandria Konstantinopoulou-Whitfield",
                                                    roles: ["mac": .owner, "trash": .member]))
        let list = PeopleView(directory: directory, setRole: { _, _, _ in }, show: { _ in }, invite: {})
            .padding(.horizontal, 20).padding(.vertical, 24)
        try await shoot(list, width: width, height: 720, scheme: scheme, layer: .canvas,
                        named: "people-list-\(platform)-\(Self.name(scheme)).png")
    }

    /// The Mac's sheet, at its own width: drawn on the Mac, `DetailSheet` keeps the Mac's 480
    /// even in an iPhone-wide frame, so an iPhone shot would only cut it off.
    @Test(arguments: [(480.0, "mac", ColorScheme.dark), (480.0, "mac", ColorScheme.light)])
    func drawsATeammatesSheet(width: Double, platform: String, scheme: ColorScheme) async throws {
        let directory = Directory.demo(now: now)
        for (index, person) in directory.teammates.enumerated() {
            let sheet = PersonSheet(directory: directory, person: person, setRole: { _, _ in }, signOut: { _ in }, itsMe: {})
            try await shoot(sheet, width: width, height: 820, scheme: scheme, layer: .sheet,
                            named: "people-person\(index)-\(platform)-\(Self.name(scheme)).png")
        }
    }

    @Test(arguments: cases)
    func drawsRemovingATeammate(width: Double, platform: String, scheme: ColorScheme) async throws {
        let directory = Directory.demo(now: now)
        let kim = directory.teammates[1]
        let sheet = PersonSheet(directory: directory, person: kim, setRole: { _, _ in }, signOut: { _ in }, itsMe: {})
        try await shoot(DestructiveConfirmation(action: sheet.removal(directory.devices(of: kim))), width: width, height: 620,
                        scheme: scheme, layer: .sheet, named: "people-remove-\(platform)-\(Self.name(scheme)).png")
        let phone = try #require(directory.devices(of: kim).first)
        try await shoot(DestructiveConfirmation(action: sheet.signOutConfirmation(phone)), width: width, height: 620,
                        scheme: scheme, layer: .sheet, named: "people-sign-out-\(platform)-\(Self.name(scheme)).png")
    }

    @Test(arguments: cases)
    func drawsTheActsForBanner(width: Double, platform: String, scheme: ColorScheme) async throws {
        var machine = sampleFleetMachines(now: now)[1]
        machine.connection = .connected
        let people = People(hostId: machine.hostId) { _ in .people(people: [person("p-tomas", "Tomas", .owner)]) }
        await people.reload()
        let banner = ActsForBanner(people: people, machine: machine, actsFor: "u-01JXK9")
        try await shoot(banner, width: width, height: 80, scheme: scheme, layer: .canvas,
                        named: "people-acts-for-\(platform)-\(Self.name(scheme)).png")
    }

    nonisolated private static func name(_ scheme: ColorScheme) -> String { scheme == .dark ? "dark" : "light" }

    private func shoot(_ content: some View, width: Double, height: Double, scheme: ColorScheme, layer: Layer,
                       named name: String) async throws {
        let view = content
            .frame(width: width, height: height, alignment: .topLeading)
            .layer(layer)
            .environment(\.colorScheme, scheme)
            .environment(\.forcedColorScheme, nil)
            .environment(\.touchLayout, width < 500)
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
