#if os(macOS)
import AppKit
import Foundation
@testable import HerderKit
import SwiftUI
import Testing

/// Draws what removing each of the two sam.security@example.com rows of the tidy Providers
/// fleet asks: the hub's login, deleted from the hub for every machine once its email is typed,
/// and trash-can-01's own login, removed from that machine alone. Attaches each; with
/// `HERDER_SCREENSHOT_DIR` set, also writes them there. Drawn in a window, as the typed field is
/// AppKit's, which `ImageRenderer` leaves out.
@MainActor struct DestructiveConfirmationScreenshotTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    @Test(arguments: [(true, "", "confirm-delete-hub-login.png"),
                      (true, "sam.security@example.com", "confirm-delete-hub-login-typed.png"),
                      (false, "", "confirm-remove-machine-login.png")])
    func drawsTheHubAndTheMachineRemovals(hub: Bool, typed: String, name: String) async throws {
        let machines = ProvidersFixture.tidyMachines(now: now)
        let logins = ProviderAccounts(machines: machines, now: now).groups.flatMap(\.logins)
        let login = try #require(logins.first { $0.title == "sam.security@example.com" && ($0.hubLogin != nil) == hub })
        let action = try #require(LoginTarget(login, machines: machines)?.removal(of: login, through: LoginChanges { _, _ in .applied }))
        let view = NSHostingView(rootView: DestructiveConfirmation(action: action, typed: typed)
            .environment(\.colorScheme, .dark))
        view.frame = CGRect(origin: .zero, size: view.fittingSize)
        #expect(view.frame.width == 440)
        let window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: .darkAqua)
        window.contentView = view
        for _ in 0..<5 {
            view.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let rep = try #require(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }
}
#endif
