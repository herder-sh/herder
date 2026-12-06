import Foundation
import Herder
@testable import HerderKit
import Testing

/// A hub's CLIProxyAPI, as the app reaches it: it records what it is sent, starts logins,
/// and signs one in when the pasted address carries the code `good`: a new one, or the login
/// the start named, again, in place.
@MainActor final class FakeLoginsHub {
    var sent: [CommandBody] = []
    var logins: [ProviderLogin] = sampleProviderLogins()
    /// The login being signed in again.
    var again: String?

    func model() -> HubLogins {
        HubLogins(hub: "h-hub") { [self] command in
            sent.append(command)
            switch command {
            case .listProviderLogins:
                return .providerLogins(logins: logins)
            case .startProviderLogin(let provider, let name):
                again = name
                return .providerLoginStarted(loginId: "state1", url: "https://\(provider).example/oauth?state=state1")
            case .completeProviderLogin(_, let address):
                guard address.contains("code=good") else {
                    throw HerderError.Rejected(info: ErrorInfo(code: .badRequest, message: "that address has no code"))
                }
                if let again, let at = logins.firstIndex(where: { $0.name == again }) {
                    logins[at].state = .active
                    logins[at].message = nil
                    return .providerLogins(logins: logins)
                }
                logins.append(ProviderLogin(name: "claude-grace@example.com.json", provider: "claude",
                                            label: "grace@example.com", email: "grace@example.com", pin: "grace",
                                            state: .active, until: nil, message: nil))
                return .providerLogins(logins: logins)
            case .setProviderLogin(let name, let label, let fallback):
                guard let at = logins.firstIndex(where: { $0.name == name }) else {
                    throw HerderError.Rejected(info: ErrorInfo(code: .notFound, message: "the proxy holds no login \(name)"))
                }
                if let label {
                    guard label.count <= 64 else {
                        throw HerderError.Rejected(info: ErrorInfo(code: .badRequest, message: "a label is 64 characters at most"))
                    }
                    logins[at].label = label.isEmpty ? logins[at].email : label
                }
                if let fallback { logins[at].fallback = fallback }
                return .providerLogins(logins: logins)
            case .removeProviderLogin(let name):
                logins.removeAll { $0.name == name }
                return .applied
            default:
                return .applied
            }
        }
    }
}

/// Three logins: one in use named by its owner, with usage; one cooling down for an hour,
/// marked fallback; one signed out.
func sampleProviderLogins(now: Date = .now) -> [ProviderLogin] {
    let resets = { (hours: Double) in now.addingTimeInterval(hours * 3600).ISO8601Format() }
    return [
        ProviderLogin(name: "claude-ada@example.com.json", provider: "claude", label: "Work", email: "ada@example.com",
                      usage: [UsageWindow(window: "five_hour", usedPercent: 42, resetsAt: resets(2)),
                              UsageWindow(window: "seven_day", usedPercent: 81, resetsAt: resets(100))],
                      pin: "work", state: .active, until: nil, message: nil),
        ProviderLogin(name: "codex-ada@example.com-plus.json", provider: "codex", label: "ada@example.com",
                      email: "ada@example.com", fallback: true,
                      usage: [UsageWindow(window: "five_hour", usedPercent: 100, resetsAt: resets(1))], pin: "codex-ada",
                      state: .coolingDown, until: now.addingTimeInterval(3600).ISO8601Format(), message: "quota exhausted"),
        ProviderLogin(name: "claude-old.json", provider: "claude", label: nil, pin: "old",
                      state: .needsSignIn, until: nil, message: "unauthorized (refresh token invalid)"),
    ]
}

@MainActor struct ProviderLoginsTests {
    @Test func addingALoginStartsItThenHandsTheHubThePastedAddress() async {
        let hub = FakeLoginsHub()
        let logins = hub.model()
        await logins.reload()
        #expect(logins.logins.count == 3)

        let adder = LoginAdder(logins: logins)
        await adder.start()
        #expect(adder.started?.url == "https://claude.example/oauth?state=state1")
        adder.address = "  http://localhost:54545/callback?state=state1  "
        #expect(await adder.complete() == false)
        #expect(adder.error == "that address has no code")
        adder.address = "http://localhost:54545/callback?code=good&state=state1\n"
        #expect(await adder.complete())
        #expect(logins.logins.map(\.label).contains("grace@example.com"))
        // Done: leaving cancels nothing.
        await adder.leave()
        #expect(hub.sent == [
            .listProviderLogins,
            .startProviderLogin(provider: "claude", name: nil),
            .completeProviderLogin(loginId: "state1", redirectUrl: "http://localhost:54545/callback?state=state1"),
            .completeProviderLogin(loginId: "state1", redirectUrl: "http://localhost:54545/callback?code=good&state=state1"),
        ])
    }

    @Test func leavingALoginBeforeItIsDoneCancelsIt() async {
        let hub = FakeLoginsHub()
        let adder = LoginAdder(logins: hub.model())
        adder.provider = "codex"
        // Not started: nothing to cancel.
        await adder.leave()
        await adder.start()
        await adder.leave()
        await adder.leave()
        #expect(hub.sent == [.startProviderLogin(provider: "codex", name: nil), .cancelProviderLogin(loginId: "state1")])
    }

    @Test func loggingALoginInAgainNamesItAndKeepsItInPlace() async {
        let hub = FakeLoginsHub()
        let logins = hub.model()
        await logins.reload()
        let old = logins.logins[2]
        #expect(logins.signedOut.map(\.name) == [old.name])

        let adder = LoginAdder(logins: logins, again: old)
        await adder.start()
        adder.address = "http://localhost:54545/callback?code=good&state=state1"
        #expect(await adder.complete())
        #expect(hub.sent == [
            .listProviderLogins,
            .startProviderLogin(provider: "claude", name: old.name),
            .completeProviderLogin(loginId: "state1", redirectUrl: "http://localhost:54545/callback?code=good&state=state1"),
        ])
        // The same login, working again, and no other.
        #expect(logins.logins.count == 3)
        #expect(logins.logins[2].name == old.name && logins.logins[2].pin == old.pin)
        #expect(logins.logins[2].state == .active)
        #expect(logins.signedOut.isEmpty)
    }

    @Test func aSignedOutLoginIsCalledOutAboveTheList() {
        let logins = sampleProviderLogins()
        let one = HubLogins.signedOutNotice([logins[2]], hub: "hub home-hub")
        #expect(one.title == "claude-old.json is signed out")
        #expect(one.message == "Sessions on it fail on every machine on hub home-hub until you sign in again.")
        let two = HubLogins.signedOutNotice([logins[0], logins[2]], hub: "hub home-hub")
        #expect(two.title == "2 logins are signed out")
    }

    /// Two logins that read the same, as two left under one email were, each show the proxy's
    /// file under it, so they never look alike.
    @Test func loginsThatReadTheSameShowWhichFileEachIs() {
        var logins = sampleProviderLogins()
        logins.append(ProviderLogin(name: "claude-ada@example.com-2.json", provider: "claude", label: "Work",
                                    email: "ada@example.com", pin: "work-2", state: .active, until: nil, message: nil))
        #expect(HubLogins.subtitle(logins[0], among: logins) == "Claude · ada@example.com · claude-ada@example.com.json")
        #expect(HubLogins.subtitle(logins[3], among: logins) == "Claude · ada@example.com · claude-ada@example.com-2.json")
        // Alone, it needs no file.
        #expect(HubLogins.subtitle(logins[0], among: Array(logins.prefix(3))) == "Claude · ada@example.com")
    }

    /// Removing a hub login says it is removed from the hub, so from every machine on it, names
    /// them, says its sign-in is gone for good, and makes the owner type its email.
    @Test func removingALoginNamesTheHubAndEveryMachineOnIt() async {
        let hub = FakeLoginsHub()
        let logins = hub.model()
        await logins.reload()
        let removal = logins.removal(logins.logins[0], hub: "home-hub", hosts: ["work-mbp", "trash-can-01"])
        #expect(removal.title == "Remove Claude login ada@example.com from hub home-hub?")
        #expect(removal.confirmTitle == "Remove from hub home-hub")
        #expect(removal.detail.isEmpty)
        #expect(removal.scope.reach == "every machine on hub home-hub")
        #expect(removal.consequences[0].hasPrefix("work-mbp and trash-can-01 stop using it now"))
        #expect(removal.recovery == nil)
        #expect(removal.irreversibleMessage
            == "The sign-in is deleted. To use ada@example.com again, someone has to sign in to Claude again.")
        #expect(removal.needsTyping && !removal.confirms("Work") && removal.confirms("ada@example.com"))
        #expect(await removal.perform() == nil)
        #expect(hub.sent.contains(.removeProviderLogin(name: "claude-ada@example.com.json")))
        #expect(logins.logins.count == 2)
    }

    /// Beside another Claude login under its email, a removal names which one goes by its own
    /// name, never its file.
    @Test func removingANamesakeNamesWhichOneGoes() async {
        let hub = FakeLoginsHub()
        hub.logins.append(ProviderLogin(name: "claude-ada@example.com-2.json", provider: "claude", label: "Personal",
                                        email: "ada@example.com", pin: "personal", state: .active, until: nil,
                                        message: nil))
        let logins = hub.model()
        await logins.reload()
        #expect(logins.removal(logins.logins[0], hub: "home-hub", hosts: []).detail == "Work")
        #expect(logins.removal(logins.logins[3], hub: "home-hub", hosts: []).detail == "Personal")
        // The Codex login under the same email is no namesake.
        #expect(logins.removal(logins.logins[1], hub: "home-hub", hosts: []).detail.isEmpty)
    }

    @Test func removingALoginListsAgain() async throws {
        let hub = FakeLoginsHub()
        let logins = hub.model()
        await logins.reload()
        try await logins.remove(logins.logins[2])
        #expect(hub.sent.last == .listProviderLogins)
        #expect(logins.logins.map(\.name) == ["claude-ada@example.com.json", "codex-ada@example.com-plus.json"])
    }

    @Test func aHubWithNoProxySaysSo() async {
        let logins = HubLogins(hub: "h-hub") { _ in
            throw HerderError.Rejected(info: ErrorInfo(code: .unsupported, message: "this hub runs no CLIProxyAPI"))
        }
        await logins.reload()
        guard case .failed(let why) = logins.list else {
            Issue.record("expected a refusal")
            return
        }
        #expect(why.contains("runs no CLIProxyAPI"))
    }

    @Test func renamingALoginSendsItsNewNameAndShowsTheHubsList() async {
        let hub = FakeLoginsHub()
        let logins = hub.model()
        await logins.reload()
        let work = logins.logins[0]
        #expect(HubLogins.ownName(work) == "Work")
        // The same name, trimmed, changes nothing.
        #expect(await logins.rename(work, to: " Work "))
        #expect(await logins.rename(work, to: "  Personal "))
        #expect(logins.logins[0].label == "Personal")
        // Emptied, it goes back to its email.
        #expect(await logins.rename(logins.logins[0], to: ""))
        #expect(logins.logins[0].label == "ada@example.com")
        #expect(HubLogins.ownName(logins.logins[0]) == "")
        // It reads as the Codex login does, but its provider already tells them apart.
        #expect(HubLogins.subtitle(logins.logins[0], among: logins.logins) == "Claude")
        #expect(hub.sent.dropFirst() == [
            .setProviderLogin(name: work.name, label: "Personal", fallback: nil),
            .setProviderLogin(name: work.name, label: "", fallback: nil),
        ])
    }

    @Test func markingALoginFallbackSendsOnlyTheMark() async {
        let hub = FakeLoginsHub()
        let logins = hub.model()
        await logins.reload()
        await logins.setFallback(logins.logins[0], true)
        #expect(logins.logins[0].fallback)
        // Already so: nothing to send.
        await logins.setFallback(logins.logins[0], true)
        await logins.setFallback(logins.logins[1], false)
        #expect(!logins.logins[1].fallback)
        #expect(hub.sent.dropFirst() == [
            .setProviderLogin(name: "claude-ada@example.com.json", label: nil, fallback: true),
            .setProviderLogin(name: "codex-ada@example.com-plus.json", label: nil, fallback: false),
        ])
    }

    @Test func aRefusedChangeShowsOnItsLoginUntilTheNext() async {
        let hub = FakeLoginsHub()
        let logins = hub.model()
        await logins.reload()
        let work = logins.logins[0]
        #expect(await logins.rename(work, to: String(repeating: "x", count: 65)) == false)
        #expect(logins.errors[work.name] == "a label is 64 characters at most")
        #expect(logins.errors[logins.logins[1].name] == nil)
        #expect(logins.logins[0].label == "Work")
        #expect(await logins.rename(work, to: "Personal"))
        #expect(logins.errors.isEmpty)
    }

    @Test func aHubThatCannotNameLoginsYetSaysSo() async {
        let logins = sampleProviderLogins()
        let model = HubLogins(hub: "h-hub") { command in
            if case .setProviderLogin = command {
                throw HerderError.Rejected(info: ErrorInfo(code: .unsupported, message: "update the hub to name its logins"))
            }
            return .providerLogins(logins: logins)
        }
        await model.reload()
        await model.setFallback(model.logins[0], true)
        #expect(model.errors[logins[0].name] == "update the hub to name its logins")
        #expect(!model.logins[0].fallback)
    }

    @Test func aLoginShowsWhatIsLeftOfItsWindowsAndNothingUnreported() {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let logins = sampleProviderLogins(now: now)
        let work = HubLogins.windows(logins[0], now: now)
        #expect(work.session?.percentLeft == 58)
        #expect(work.weekly?.percentLeft == 19)
        #expect(work.session?.resets == "2h 0m")
        let codex = HubLogins.windows(logins[1], now: now)
        #expect(codex.session?.percentLeft == 0 && codex.weekly == nil)
        let old = HubLogins.windows(logins[2], now: now)
        #expect(old.session == nil && old.weekly == nil)
        // The email shows under an owner's own name only, and a fallback says so.
        #expect(logins.map { HubLogins.subtitle($0, among: logins) }
            == ["Claude · ada@example.com", "Codex · fallback", "Claude"])
    }

    @Test func eachStateReadsAsWhatItMeans() {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let logins = sampleProviderLogins(now: now)
        #expect(HubLogins.stateLabel(logins[0], now: now) == "In use")
        #expect(HubLogins.stateLabel(logins[1], now: now).hasPrefix("Cooling down, back in 1"))
        #expect(HubLogins.stateLabel(logins[1], now: now.addingTimeInterval(7200)) == "Cooling down")
        #expect(HubLogins.stateLabel(logins[2], now: now) == "Signed out")
    }
}

#if os(macOS)
import AppKit
import SwiftUI

/// Draws the hub page's Logins tab, and the Add Login sheet at each step, as the app's dark
/// appearance shows them, and attaches them; with `HERDER_SCREENSHOT_DIR` set, also writes them
/// there.
@MainActor struct ProviderLoginsScreenshotTests {
    @Test func drawsTheLoginsTab() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        fleet.setMachinesForTesting(sampleFleetMachines())
        let hub = FakeLoginsHub()
        let page = HubPage(fleet: fleet, hub: "h-hub", tab: .logins,
                             secrets: HubSecrets(hub: "h-hub") { _ in .applied }, logins: hub.model())
        try await shoot(page, named: "hub-logins.png", width: 1100, height: 460)
    }

    @Test func drawsTheAddLoginSheetAtEachStep() async throws {
        let hub = FakeLoginsHub()
        try await shoot(AddProviderLoginSheet(adder: LoginAdder(logins: hub.model())), named: "add-login-start.png",
                        width: 560, height: 480)
        // Its own: closing a sheet cancels the login it started.
        let adder = LoginAdder(logins: hub.model())
        await adder.start()
        adder.address = "http://localhost:54545/callback?code=abc"
        try await shoot(AddProviderLoginSheet(adder: adder), named: "add-login-paste.png", width: 560, height: 480)
        let again = LoginAdder(logins: hub.model(), again: hub.logins[2])
        await again.start()
        try await shoot(AddProviderLoginSheet(adder: again), named: "log-in-again.png", width: 560, height: 480)
    }

    private func shoot(_ view: some View, named name: String, width: CGFloat, height: CGFloat) async throws {
        let host = NSHostingView(rootView: view.environment(\.colorScheme, .dark).background(Theme.canvas))
        host.appearance = NSAppearance(named: .darkAqua)
        host.frame = NSRect(x: 0, y: 0, width: width, height: height)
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
