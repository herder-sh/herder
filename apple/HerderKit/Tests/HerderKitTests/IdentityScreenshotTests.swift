#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws screens 2 and 4 of docs/mockups/identity.html on the mockup's demo fleet, as the app's
/// dark appearance shows them: approving a new machine and then its success, approving a
/// terminal's sign-in, and Claim your machines.
/// Attaches each; with `HERDER_SCREENSHOT_DIR` set, also writes them there as
/// `identity-<screen>-<width>.png`.
@MainActor struct IdentityScreenshotTests {
    private let now = Timestamp.date("2026-10-29T12:00:00Z")!

    @Test func drawsApprovingAMachine() async throws {
        let approval = Approval(ApprovalTests.machine, authenticator: FakeAuthenticator()) { _, _ in nil }
        let sheet = { (biometry: String) in
            ApprovalSheet(approval: approval, teammates: ["Sam", "Kim"], hubs: ["herder-hub-0", "draugelis hub"],
                          biometry: biometry)
        }
        try await shoot(phone(sheet("Face ID")), width: Self.phone.width, layer: .canvas, named: "identity-approve-iphone.png")
        try await shoot(sheet("Touch ID"), width: Self.mac, named: "identity-approve-mac.png")
        await approval.approve()
        try await shoot(phone(sheet("Face ID")), width: Self.phone.width, layer: .canvas, named: "identity-approved-iphone.png")
        try await shoot(sheet("Touch ID"), width: Self.mac, named: "identity-approved-mac.png")
    }

    @Test func drawsApprovingATerminal() async throws {
        let request = ApprovalRequest(kind: .login, name: "trash-can-01", code: "K7Q4PD",
                                      fingerprint: ApprovalTests.fingerprint, hosts: ["10.0.4.21:7447"],
                                      login: .known(client: "herder-tui/0.33.0", address: "203.0.113.7", route: .direct,
                                                    startedAt: "2026-10-29T12:00:00Z"))
        let approval = Approval(request, authenticator: FakeAuthenticator()) { _, _ in nil }
        try await shoot(phone(ApprovalSheet(approval: approval, biometry: "Face ID", now: now)), width: Self.phone.width, layer: .canvas,
                        named: "identity-login-iphone.png")
        try await shoot(ApprovalSheet(approval: approval, biometry: "Touch ID", now: now), width: Self.mac, named: "identity-login-mac.png")
        await approval.approve()
        try await shoot(phone(ApprovalSheet(approval: approval, biometry: "Face ID", now: now)), width: Self.phone.width, layer: .canvas,
                        named: "identity-login-done-iphone.png")
    }

    @Test(arguments: [("mac", 560.0), ("iphone", 390.0)])
    func drawsClaim(width: (name: String, points: Double)) async throws {
        let claim = Claim(.demo, authenticator: FakeAuthenticator()) { _, _ in .applied }
        try await shoot(claimSheet(claim, width: width.points), width: width.points, named: "identity-claim-\(width.name).png")
        try await shoot(claimSheet(claim, width: width.points), width: width.points, scheme: .light,
                        named: "identity-claim-\(width.name)-light.png")
    }

    /// Two of the mockup's machines on herder 0.16: they offer Update, and one that refused says why.
    @Test(arguments: [("mac", 560.0), ("iphone", 390.0)])
    func drawsClaimWithOldMachines(width: (name: String, points: Double)) async throws {
        var plan = ClaimPlan.demo
        plan.machines[1].version = "0.16.0"
        plan.machines[2].version = "0.16.0"
        let claim = Claim(plan, authenticator: FakeAuthenticator()) { hostId, command in
            if hostId == "draugelis-hub", case .claimUsers = command {
                throw HerderError.Local(detail: "the hub is read-only while it restores")
            }
            return try await ClaimTests.Machines().send(hostId, command)
        }
        await claim.claim()
        claim.update("draugelis")
        try await shoot(claimSheet(claim, width: width.points), width: width.points, named: "identity-claim-old-\(width.name).png")
        try await shoot(claimSheet(claim, width: width.points), width: width.points, scheme: .light,
                        named: "identity-claim-old-\(width.name)-light.png")
    }

    /// Claim your machines as `ClaimSheet` lays it out, at the Mac sheet's width or the iPhone's.
    private func claimSheet(_ claim: Claim, width: Double) -> some View {
        SheetPreview(title: ClaimSheet.title, subtitle: claim.plan.headline, hint: claim.plan.detail) {
            ClaimContent(claim: claim)
        } footer: {
            ClaimButtons(claim: claim)
        }
        .frame(width: width, height: width < 500 ? Self.phone.height : 620)
    }

    /// The Mac's approval sheet.
    private static let mac = 400.0

    /// An iPhone's screen: Fleet behind, the sheet risen from the bottom.
    private static let phone = CGSize(width: 390, height: 844)

    private func phone(_ sheet: some View) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Fleet").font(Theme.body).foregroundStyle(Theme.secondary).padding(.horizontal, 18).padding(.top, 56)
            Spacer(minLength: 0)
            sheet.clipShape(.rect(cornerRadius: 22)).padding(.horizontal, 8).padding(.bottom, 8)
        }
        .frame(width: Self.phone.width, height: Self.phone.height)
        .environment(\.touchLayout, true)
    }

    private func shoot(_ content: some View, width: Double, layer: Layer = .sheet, scheme: ColorScheme = .dark,
                       named name: String) async throws {
        let view = content
            .frame(width: width, alignment: .topLeading)
            .fixedSize(horizontal: false, vertical: true)
            .layer(layer)
            .environment(\.colorScheme, scheme)
            .environment(\.forcedColorScheme, scheme == .dark ? .dark : nil)
            .environment(\.touchLayout, width < 500)
        let host = NSHostingView(rootView: view)
        host.appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
        host.frame = NSRect(origin: .zero, size: host.fittingSize)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<3 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(50))
        }
        host.frame = NSRect(origin: .zero, size: host.fittingSize)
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
