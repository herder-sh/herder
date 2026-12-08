#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws inviting a teammate and joining from the invite, as the app's dark appearance shows
/// them, at the Mac's sheet width and the iPhone's: the Invite form, the link it made, and the
/// teammate's first launch from it before and after joining. Attaches each; with
/// `HERDER_SCREENSHOT_DIR` set, also writes them there as `invite-<screen>-<platform>.png`.
@MainActor struct InviteScreenshotTests {
    nonisolated static let widths = [(560.0, "mac"), (390.0, "iphone")]
    private let now = Timestamp.date("2026-10-26T09:00:00Z")!
    /// What asks for the passkey at `width`: the iPhone's Face ID, the Mac's Touch ID.
    private func biometry(_ width: Double) -> String { width < 500 ? "Face ID" : "Touch ID" }
    private let sign: PasskeySigner = { _ in throw HerderError.Local(detail: "unused") }

    nonisolated static let names = ["devbox", "nas", "build-01", "studio", "mac-mini-in-the-upstairs-office"]

    /// Each machine's invite, as it would mint it.
    nonisolated static func machine(_ index: Int) -> InviteLink.Machine {
        InviteLink.Machine(hosts: ["\(names[index]).tailnet.ts.net:7447", "192.168.1.\(20 + index):7447"],
                           fingerprint: String(repeating: String(format: "%02x", index + 0x90), count: 32),
                           invite: "Kq3vX9mPz2L\(index)", name: names[index])
    }

    private func maker() -> InviteMaker {
        let expiresAt = now.addingTimeInterval(9 * 60 + 41)
        let maker = InviteMaker(machines: Self.names.map { InviteMaker.Machine(hostId: $0, name: $0) }) { role, machine, _ in
            FleetPeople.Invite(role: role, machine: Self.machine(Self.names.firstIndex(of: machine.hostId) ?? 0),
                               expiresAt: expiresAt)
        }
        maker.name = "Lina"
        maker.by = "Tomas"
        return maker
    }

    @Test(arguments: widths)
    func drawsTheInviteForm(width: Double, platform: String) throws {
        let maker = maker()
        try shoot(SheetPreview(title: InviteSheetView.title, subtitle: InviteSheetView.subtitle,
                                hint: "\(biometry(width)) asks once for each machine.") {
            InviteForm(maker: maker)
        } footer: {
            Spacer()
            ActionButton(title: "Create Invite Link", style: .primary) {}.frame(maxWidth: 220)
        }, width: width, height: 760, named: "invite-form-\(platform).png")
    }

    @Test(arguments: widths)
    func drawsTheInviteLink(width: Double, platform: String) async throws {
        let maker = maker()
        await maker.make(sign: sign)
        let link = try #require(maker.link)
        try shoot(SheetPreview(title: "Invite for Lina", subtitle: link.summary, hint: "") {
            InviteLinkPanel(link: link, expiresAt: maker.expiresAt, now: now)
        } footer: {
            Spacer()
            InviteLinkButtons(link: link.string)
        }, width: width, height: 620, named: "invite-link-\(platform).png")
    }

    private func join() -> InviteJoin {
        InviteJoin(InviteLink(machines: (0..<5).map(Self.machine), role: .member, by: "Tomas", label: "Lina"),
                   known: { _ in nil }) { machine, name in
            (machine.title, person("p-lina", name, .member))
        } accept: { machine, _ in
            switch machine.title {
            case "build-01": throw HerderError.Unreachable(detail: "timed out")
            case "studio": throw HerderError.Rejected(info: ErrorInfo(code: .forbidden, message: "used"))
            default: return machine.title
            }
        }
    }

    @Test(arguments: widths)
    func drawsJoiningFromAnInvite(width: Double, platform: String) throws {
        let join = join()
        try shoot(SheetPreview(title: join.title, subtitle: join.subtitle, hint: join.hint(biometry: biometry(width))) {
            JoinInviteContent(join: join)
        } footer: {
            Spacer()
            JoinInviteButtons(join: join, biometry: biometry(width))
        }, width: width, height: 860, named: "invite-join-\(platform).png")
    }

    @Test(arguments: widths)
    func drawsHowJoiningWent(width: Double, platform: String) async throws {
        let join = join()
        await join.run()
        try shoot(SheetPreview(title: join.title, subtitle: "", hint: join.hint(biometry: biometry(width))) {
            JoinInviteContent(join: join)
        } footer: {
            Spacer()
            JoinInviteButtons(join: join, biometry: biometry(width))
        }, width: width, height: 620, named: "invite-joined-\(platform).png")
    }

    /// Draws `preview` dark as `name`, and light as `name` with "-light" before its extension.
    private func shoot(_ preview: some View, width: Double, height: Double, named name: String) throws {
        try shoot(preview, width: width, height: height, scheme: .dark, named: name)
        try shoot(preview, width: width, height: height, scheme: .light, named: name.replacing(".png", with: "-light.png"))
    }

    private func shoot(_ preview: some View, width: Double, height: Double, scheme: ColorScheme, named name: String) throws {
        let root = preview
            .environment(\.colorScheme, scheme)
            .environment(\.forcedColorScheme, nil)
            .environment(\.touchLayout, width < 500)
            .frame(width: width, height: height)
        let view = NSHostingView(rootView: root)
        view.frame = CGRect(x: 0, y: 0, width: width, height: height)
        let window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
        window.contentView = view
        view.layoutSubtreeIfNeeded()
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
