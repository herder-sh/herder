#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws Hub › Add at the Mac sheet's width and the iPhone's, light and dark: what are you
/// adding; a phone looking nearby, found, by QR code and signed in; a browser's code typed,
/// found, wrong, and signed in, and the way for one with no herder, with and without a sign-in
/// link. With `HERDER_SCREENSHOT_DIR` set, also writes them there.
@MainActor struct AddSheetScreenshotTests {
    nonisolated static let widths = AddDeviceScreenshotTests.widths

    /// A link whose hub pass has 14:32 left at `now`, its hub reached at a `wss://` address.
    static let now = Date(timeIntervalSince1970: 4_000_000_000)
    static var passLink: FleetLink {
        var link = AddDeviceScreenshotTests.link
        link.machines[0].hosts.append("wss://hub.example.com")
        link.machines[0].pass = SignInPass(wireguard: nil, relay: RelayGrant(
            url: "https://relay.example.workers.dev", token: "t",
            expiresAt: (now + 872).formatted(.iso8601)))
        return link
    }

    static let browser = HerderKit.ApprovalRequest(
        kind: .login, name: "home-hub", code: "KQ7T4X", fingerprint: "ab", hosts: [],
        login: .known(client: "Chrome on macOS", address: nil, route: .direct,
                      startedAt: (now - 12).formatted(.iso8601)))

    static func reach(_ platform: String) -> String {
        platform == "mac"
            ? AddBrowser.reach(hub: "home-hub", machines: ["build-box", "studio-mac"], thisMac: true)
            : AddBrowser.reach(hub: "home-hub", machines: ["studio-mac", "build-box"], thisMac: false)
    }

    /// The steps' heights, as their sheets set them.
    static func phoneHeight(_ platform: String) -> Double { platform == "mac" ? 420 : 600 }
    static func browserHeight(_ platform: String) -> Double { platform == "mac" ? 440 : 560 }

    private func shoot(_ view: some View, width: Double, height: Double, named name: String) throws {
        try AddDeviceScreenshotTests().shoot(view, width: width, height: height, named: name)
    }

    @Test(arguments: widths)
    func drawsWhatAreYouAdding(width: Double, platform: String) throws {
        try shoot(AddChooser(thisMac: platform == "mac") { _ in }, width: width, height: 340,
                  named: "\(platform)-add-choices.png")
    }

    // MARK: Phone

    private func phone(_ approval: NearbyApproval?, platform: String, showsCode: Bool = false,
                       joined: String? = nil) -> some View {
        let (device, biometry) = AddDeviceScreenshotTests.device(platform)
        return AddPhoneView(nearby: approval, showsCode: showsCode, link: .success(Self.passLink), joined: joined,
                            signedIn: signedInLine(hub: "home-hub", machines: 3), biometry: biometry, device: device,
                            now: Self.now, back: {}, showCode: {}, addAnother: {})
    }

    @Test(arguments: widths)
    func drawsAPhoneLookedForNearby(width: Double, platform: String) throws {
        let pair = NearbyTests.Pair()
        pair.approval.start()
        try shoot(phone(pair.approval, platform: platform), width: width, height: Self.phoneHeight(platform),
                  named: "\(platform)-add-phone-nearby.png")
    }

    @Test(arguments: widths)
    func drawsAPhoneFoundNearby(width: Double, platform: String) throws {
        let mac = platform == "mac"
        let pair = NearbyTests.Pair(approver: mac ? "Tomas’s MacBook Pro" : "iPhone", joiner: mac ? "iPhone 16 Pro" : "iPad Air")
        pair.meet()
        try shoot(phone(pair.approval, platform: platform), width: width, height: Self.phoneHeight(platform),
                  named: "\(platform)-add-phone-found.png")
    }

    @Test(arguments: widths)
    func drawsAPhonesQRCode(width: Double, platform: String) throws {
        let pair = NearbyTests.Pair()
        pair.approval.start()
        try shoot(phone(pair.approval, platform: platform, showsCode: true), width: width, height: Self.phoneHeight(platform),
                  named: "\(platform)-add-phone-code.png")
    }

    @Test(arguments: widths)
    func drawsAPhoneSignedIn(width: Double, platform: String) throws {
        try shoot(phone(nil, platform: platform, joined: platform == "mac" ? "iPhone 16 Pro" : "iPad Air"),
                  width: width, height: Self.phoneHeight(platform), named: "\(platform)-add-phone-done.png")
    }

    // MARK: Browser

    private func browser(_ signIn: BrowserSignIn, platform: String, noHerder: Bool = false,
                         signInLink: String? = nil) -> some View {
        AddBrowserView(signIn: signIn, hub: "home-hub", reach: Self.reach(platform), signInLink: signInLink,
                       expiresAt: Self.now + 872, noHerder: .constant(noHerder), scan: {},
                       biometry: AddDeviceScreenshotTests.device(platform).biometry, now: Self.now,
                       back: {}, addAnother: {})
    }

    /// A sign-in whose code `code` finds `Self.browser`, or nothing.
    private func signIn(_ code: String = "") async -> BrowserSignIn {
        let signIn = BrowserSignIn(lookUp: { code in
            guard code == "KQ7T4X" else { throw BrowserSignIn.NoBrowserWaiting() }
            return Self.browser
        }, approve: { _ in })
        signIn.code = code
        await signIn.settled()
        return signIn
    }

    @Test(arguments: widths)
    func drawsABrowsersCodeToEnter(width: Double, platform: String) async throws {
        try shoot(browser(await signIn(), platform: platform), width: width, height: Self.browserHeight(platform),
                  named: "\(platform)-add-browser.png")
    }

    @Test(arguments: widths)
    func drawsABrowserFoundByItsCode(width: Double, platform: String) async throws {
        try shoot(browser(await signIn("KQ7-T4X"), platform: platform), width: width, height: Self.browserHeight(platform),
                  named: "\(platform)-add-browser-found.png")
    }

    @Test(arguments: widths)
    func drawsAWrongCode(width: Double, platform: String) async throws {
        try shoot(browser(await signIn("KQ7-T4B"), platform: platform), width: width, height: Self.browserHeight(platform),
                  named: "\(platform)-add-browser-missing.png")
    }

    @Test(arguments: widths)
    func drawsABrowserSignedIn(width: Double, platform: String) async throws {
        let signIn = await signIn("KQ7-T4X")
        await signIn.approve()
        try shoot(browser(signIn, platform: platform), width: width, height: 300,
                  named: "\(platform)-add-browser-done.png")
    }

    /// No herder on that computer: why, while the hub is on the home network only.
    @Test(arguments: widths)
    func drawsNoHerderOnThatComputer(width: Double, platform: String) async throws {
        try shoot(browser(await signIn(), platform: platform, noHerder: true), width: width, height: 360,
                  named: "\(platform)-add-browser-no-herder.png")
    }

    /// No herder on that computer, with the hub at a `wss://` address: a sign-in link to send.
    @Test(arguments: widths)
    func drawsASignInLink(width: Double, platform: String) async throws {
        try shoot(browser(await signIn(), platform: platform, noHerder: true,
                          signInLink: AddBrowser.signInLink(Self.passLink)),
                  width: width, height: 360, named: "\(platform)-add-browser-link.png")
    }
}
#endif
