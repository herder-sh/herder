#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws getting a second device onto your machines, at the Mac sheet's width and the
/// iPhone's: Add › A device of yours waiting, and with a request nearby; the receiving side with
/// each machine reached before Face ID, after signing in with some needing you, and done.
/// With `HERDER_SCREENSHOT_DIR` set, also writes them there.
@MainActor struct AddDeviceScreenshotTests {
    nonisolated static let widths = [(560.0, "mac"), (390.0, "ios")]

    /// The machines the sharing device names in its link: mini-k8s only on Tailscale.
    nonisolated static let machines = [
        ("devbox-in-the-upstairs-office", "192.168.1.20"), ("nas", "192.168.1.31"), ("build-01", "192.168.1.147"),
        ("mini-k8s", "100.71.3.22"), ("studio", "192.168.1.60"),
    ]

    nonisolated static func machine(_ n: Int) -> FleetMachine {
        FleetMachine(hosts: ["\(machines[n].1):7447"], fingerprint: String(repeating: String(format: "%02x", n + 1), count: 32),
                     name: machines[n].0)
    }

    /// The person sharing them, with their one passkey.
    nonisolated static let person = FleetPerson(name: "Tomas", passkeys: ["Y3JlZC0x"])

    static let link = FleetLink(person: person, machines: machines.indices.map(machine))

    static func device(_ platform: String) -> (device: String, biometry: String) {
        platform == "mac" ? ("Mac", "Touch ID") : ("iPhone", "Face ID")
    }

    /// The receiving side of `link`: mini-k8s unreachable, studio knowing you by another
    /// passkey, nas knowing nobody by this one.
    static func join(refuses: Bool = true) -> FleetJoin {
        FleetJoin(link, known: { _ in nil }, check: { machine in
            if machine.name == "mini-k8s" { throw HerderError.Unreachable(detail: "timed out") }
        }) { machine in
            if refuses, machine.name == "studio" {
                throw HerderError.SignInRefused(refusal: .otherPasskey(passkeys: [
                    RefusedPasskey(label: "Tomas", aaguid: "bada5566-a7aa-401f-bd96-45619a55120d"),
                ]), detail: "another passkey")
            }
            if refuses, machine.name == "nas" {
                throw HerderError.SignInRefused(refusal: .unknownPerson(owners: ["Ada"]), detail: "unknown")
            }
            return machine.name ?? "?"
        }
    }

    /// Add › A device of yours, waiting: what to do on the new device, looking nearby, and the
    /// code under it as the way round.
    @Test(arguments: widths)
    func drawsWaitingForYourNewDevice(width: Double, platform: String) throws {
        let pair = NearbyTests.Pair()
        pair.approval.start()
        try shoot(addDevice(pair.approval, platform: platform), width: width, height: 860, named: "\(platform)-add-device.png")
    }

    /// A new device nearby asks while it waits: its request, with the code both screens show,
    /// over the QR code.
    @Test(arguments: widths)
    func drawsANearbyDevicesRequest(width: Double, platform: String) throws {
        let mac = platform == "mac"
        let pair = NearbyTests.Pair(approver: mac ? "Tomas’s MacBook Pro" : "iPhone", joiner: mac ? "Tomas’s iPhone" : "Studio Mac")
        pair.meet()
        try shoot(addDevice(pair.approval, platform: platform), width: width, height: 960, named: "\(platform)-add-device-nearby.png")
    }

    /// A new device found, connecting, before its request is up.
    @Test(arguments: widths)
    func drawsANearbyDeviceFound(width: Double, platform: String) throws {
        let mac = platform == "mac"
        let pair = NearbyTests.Pair(approver: mac ? "Tomas’s MacBook Pro" : "iPhone", joiner: mac ? "Tomas’s iPhone" : "Studio Mac")
        pair.approval.start()
        pair.air.find(pair.phone, pair.mac)
        try shoot(addDevice(pair.approval, platform: platform), width: width, height: 860, named: "\(platform)-add-device-found.png")
    }

    /// The card that pops up when a new device goes away before it finished, rather than the
    /// request vanishing.
    @Test(arguments: widths)
    func drawsTheNearbyCardOfARequestDropped(width: Double, platform: String) throws {
        let mac = platform == "mac"
        let pair = NearbyTests.Pair(approver: mac ? "Tomas’s MacBook Pro" : "Tomas’s iPhone", joiner: mac ? "Tomas’s iPhone" : "Studio Mac")
        pair.meet()
        pair.air.lose(pair.phone, pair.mac)
        let (device, biometry) = Self.device(platform)
        try shoot(NearbyPopup(approval: pair.approval, biometry: biometry, device: device),
                  width: mac ? 460 : width, height: mac ? 240 : 300, touch: !mac, named: "\(platform)-nearby-dropped.png")
    }

    /// The card that pops up on its own while herder is open and a new device nearby asks: a
    /// Mac's sheet over the window, and an iPhone's bottom sheet at its medium height.
    @Test(arguments: widths)
    func drawsTheNearbyCardThatPopsUp(width: Double, platform: String) throws {
        let mac = platform == "mac"
        let pair = NearbyTests.Pair(approver: mac ? "Tomas’s MacBook Pro" : "Tomas’s iPhone", joiner: mac ? "Tomas’s iPhone" : "Studio Mac")
        pair.meet()
        let (device, biometry) = Self.device(platform)
        try shoot(NearbyPopup(approval: pair.approval, biometry: biometry, device: device),
                  width: mac ? 460 : width, height: mac ? 340 : 420, touch: !mac, named: "\(platform)-nearby-popup.png")
    }

    /// Each kind of new device: a phone's QR code with Copy link beside it, a browser's and a
    /// computer's link as text; with the hub pass's expiry.
    @Test(arguments: widths)
    func drawsEachKindOfNewDevice(width: Double, platform: String) throws {
        for adding in NewDevice.allCases {
            let pair = NearbyTests.Pair()
            pair.approval.start()
            try shoot(addDevice(pair.approval, platform: platform, adding: adding, link: Self.passLink),
                      width: width, height: 760, named: "\(platform)-add-device-\(adding.title.lowercased()).png")
        }
    }

    /// A browser on a Mac away from home, reaching the hub only through its own WireGuard,
    /// with herder not running on it: the sheet says so over the link.
    @Test func drawsABrowserHereThatCantReachTheHub() throws {
        let pair = NearbyTests.Pair()
        pair.approval.start()
        try shoot(addDevice(pair.approval, platform: "mac", adding: .browser, link: Self.passLink,
                            browserHere: AddDeviceContent.browserHere(reached: false, daemon: false)),
                  width: 560, height: 820, named: "mac-add-device-browser-here.png")
    }

    /// A Mac sheet in a short window: Copy link stays in sight, beside the code.
    @Test func drawsCopyLinkInAShortMacWindow() throws {
        let pair = NearbyTests.Pair()
        pair.approval.start()
        try shoot(addDevice(pair.approval, platform: "mac", link: Self.passLink), width: 560, height: 420,
                  named: "mac-add-device-short.png")
    }

    /// `link` with a hub pass that has 14:32 left at `now`.
    static let now = Date(timeIntervalSince1970: 4_000_000_000)
    static var passLink: FleetLink {
        var link = Self.link
        link.machines[0].pass = SignInPass(wireguard: nil, relay: RelayGrant(
            url: "https://relay.example.workers.dev", token: "t",
            expiresAt: (now + 872).formatted(.iso8601)))
        return link
    }

    private func addDevice(_ approval: NearbyApproval, platform: String, adding: NewDevice = .phone,
                           link: FleetLink = Self.link, browserHere: String? = nil) -> some View {
        let (device, biometry) = Self.device(platform)
        return SheetPreview(title: AddDeviceSheet.title, subtitle: AddDeviceSheet.subtitle, hint: "") {
            if approval.state.says { NearbyRequestCard(approval: approval, biometry: biometry, device: device) }
            AddDeviceContent(link: link, adding: adding, browserHere: browserHere, now: Self.now)
            if !approval.state.says { NearbyRequestCard(approval: approval, biometry: biometry, device: device) }
        } footer: {
            AddDeviceButtons()
        }
    }

    /// Before Face ID: every machine reached but mini-k8s, which says why; the link's person
    /// signs in.
    @Test(arguments: widths)
    func drawsReachingTheMachinesBeforeSigningIn(width: Double, platform: String) async throws {
        let join = Self.join()
        await join.check()
        try shoot(join: join, platform: platform, width: width, named: "\(platform)-join-fleet.png")
    }

    /// After Face ID: two signed in, studio and nas refused the passkey, mini-k8s still
    /// unreachable.
    @Test(arguments: widths)
    func drawsWhatIsLeftAfterSigningIn(width: Double, platform: String) async throws {
        let join = Self.join()
        await join.check()
        await join.run()
        try shoot(join: join, platform: platform, width: width, named: "\(platform)-join-fleet-left.png")
    }

    @Test(arguments: widths)
    func drawsSignedInToEveryMachine(width: Double, platform: String) async throws {
        let join = FleetJoin(Self.link, known: { _ in nil }, check: { _ in }) { $0.name ?? "?" }
        await join.check()
        await join.run()
        try shoot(join: join, platform: platform, width: width, named: "\(platform)-join-fleet-done.png")
    }

    private func shoot(join: FleetJoin, platform: String, width: Double, named name: String) throws {
        let (device, biometry) = Self.device(platform)
        try shoot(SheetPreview(title: join.title(device: device), subtitle: join.subtitle, hint: join.hint(biometry: biometry)) {
            JoinFleetContent(join: join, device: device, biometry: biometry)
        } footer: {
            JoinFleetButtons(join: join, biometry: biometry)
        }, width: width, height: 1000, named: name)
    }

    /// Draws `preview` dark as `name`, and light as `name` with "-light" before its extension.
    /// `touch` is the iPhone's layout; by default, below 500 pt.
    private func shoot(_ preview: some View, width: Double, height: Double, touch: Bool? = nil, named name: String) throws {
        try shoot(preview, width: width, height: height, touch: touch ?? (width < 500), scheme: .dark, named: name)
        try shoot(preview, width: width, height: height, touch: touch ?? (width < 500), scheme: .light,
                  named: name.replacing(".png", with: "-light.png"))
    }

    private func shoot(_ preview: some View, width: Double, height: Double, touch: Bool, scheme: ColorScheme,
                       named name: String) throws {
        let root = preview
            .environment(\.colorScheme, scheme)
            .environment(\.forcedColorScheme, nil)
            .environment(\.touchLayout, touch)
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

/// A sheet as the Mac draws it (`SheetScaffold`, 560 wide), or at the iPhone's width its
/// content as the phone's full-width sheet lays it out. The invite and claim tests draw theirs
/// with it too.
struct SheetPreview<Content: View, Footer: View>: View {
    let title: String
    let subtitle: String
    let hint: String
    @ViewBuilder var content: Content
    @ViewBuilder var footer: Footer

    var body: some View {
        // The Mac's sheet as tall as the frame it is drawn in: a taller one would be centred
        // in it, its title and buttons cut off.
        GeometryReader { frame in
            sheet(height: frame.size.height)
        }
    }

    private func sheet(height: CGFloat) -> some View {
        ViewThatFits(in: .horizontal) {
            SheetScaffold(title: title, subtitle: subtitle, height: height, hint: hint) {
                content
            } footer: {
                footer
            }
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(title).font(.title3.weight(.bold)).foregroundStyle(Theme.text)
                    if !subtitle.isEmpty {
                        Text(subtitle).font(.subheadline).foregroundStyle(Theme.secondary)
                    }
                }
                .padding(20)
                VStack(alignment: .leading, spacing: 18) { content }
                    .padding(.horizontal, 20)
                Spacer(minLength: 20)
                Rectangle().fill(Theme.stroke).frame(height: 1)
                VStack(alignment: .leading, spacing: 10) {
                    if !hint.isEmpty {
                        Text(hint).font(.footnote).foregroundStyle(Theme.tertiary)
                    }
                    HStack(spacing: 10) { footer }
                }
                .padding(16)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .layer(.sheet)
        }
    }
}
#endif
