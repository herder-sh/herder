#if os(macOS)
import AppKit
import Foundation
@testable import HerderKit
import SwiftUI
import Testing

/// Draws what removing each of the two sam.security@example.com rows of the tidy Providers
/// fleet asks: the hub's login, deleted from the hub for every machine once its email is typed,
/// and trash-can-01's own login, removed from that machine alone. Attaches each; with
/// `HERDER_SCREENSHOT_DIR` set, also writes them there.
@MainActor struct DestructiveConfirmationScreenshotTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    @Test(arguments: [(true, "", "confirm-delete-hub-login.png"),
                      (true, "sam.security@example.com", "confirm-delete-hub-login-typed.png"),
                      (false, "", "confirm-remove-machine-login.png")])
    func drawsTheHubAndTheMachineRemovals(hub: Bool, typed: String, name: String) throws {
        let machines = ProvidersFixture.tidyMachines(now: now)
        let logins = ProviderAccounts(machines: machines, now: now).groups.flatMap(\.logins)
        let login = try #require(logins.first { $0.title == "sam.security@example.com" && ($0.hubLogin != nil) == hub })
        let confirmation = try #require(LoginTarget(login, machines: machines)?.removal(of: login))
        let view = DestructiveConfirmationView(confirmation, typed: typed, cancel: {}, confirm: {})
            .environment(\.colorScheme, .dark)
        let renderer = ImageRenderer(content: view)
        renderer.scale = 2
        let image = try #require(renderer.nsImage)
        #expect(image.size.width == 440)
        let tiff = try #require(image.tiffRepresentation)
        let png = try #require(NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:]))
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }
}
#endif
