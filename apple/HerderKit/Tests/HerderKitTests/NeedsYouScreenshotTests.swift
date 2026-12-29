#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws everything that waits on the user, in the dark and light appearance, at the Mac's
/// width and an iPhone's: a command's approval card, whole and as the Board lists it, a
/// single-choice question and a `store_secret`, the transcript's question records, the sign-in,
/// usage limit and turn failure cards, the machine and terminal approval sheets, a failed
/// approval, a terminal's request, and the wait for a free turn. Attaches each; with `HERDER_SCREENSHOT_DIR` set, also writes them there as
/// `needs-you-<what>-<device>-<scheme>.png`.
@MainActor struct NeedsYouScreenshotTests {
    private static let devices: [(String, Double)] = [("mac", 520), ("iphone", 390)]
    private static let schemes: [(String, ColorScheme)] = [("dark", .dark), ("light", .light)]

    private static let session = SessionSummary(
        key: SessionKey(hostId: "h1", sessionId: "s1"), title: "Ship the SIEM audit-log export",
        project: "siem", branch: "", machine: "devbox", state: .needsYou, activity: "", age: "now")

    @Test func drawsTheRequestCards() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("no profile")
            return
        }
        var command = PendingRequest(
            requestId: "a1", session: Self.session,
            kind: .approval(summary: "Bash: rm -rf build/ && cargo build --release"),
            since: .now, age: "1m ago")
        command.reason = "Exceeds the primary's authority"
        command.more = 2
        let question = PendingRequest(
            requestId: "q1", session: Self.session,
            kind: .question(text: """
                Which branch should the export land on?

                - **main (Recommended)**: Ships with the next release
                - **release/0.21**: Backport to the current release
                """, choices: ["main (Recommended)", "release/0.21"], multiSelect: false),
            since: .now, age: "3m ago")
        var store = PendingRequest(
            requestId: "s1", session: Self.session,
            kind: .approval(summary: "Store ~/Downloads/AuthKey_9WJ.p8 as ASC_PRIVATE_KEY"),
            since: .now, age: "now")
        store.secret = SecretStoreRequest(
            path: "~/Downloads/AuthKey_9WJ.p8", bytes: 257, fingerprint: "2bb80d53", set: "personal",
            name: "ASC_PRIVATE_KEY", description: "App Store Connect API key", deleteFileAfter: true)
        for (name, request) in [("command", command), ("question", question), ("store-secret", store)] {
            try await shootAll(name) { RequestCard(request: request, fleet: fleet, open: { _ in }) }
        }
        try await shootAll("command-compact") { RequestCard(request: command, fleet: fleet, open: { _ in }, compact: true) }
    }

    @Test func drawsTheQuestionRecords() async throws {
        let text = """
            Which branch should the export land on?

            - **main (Recommended)**: Ships with the next release
            - **release/0.21**: Backport to the current release
            """
        let choices = ["main (Recommended)", "release/0.21"]
        let waiting = AskedQuestion(id: "q1", seq: 1, text: text, choices: choices, routedTo: .user, reason: .timeout,
                                    answer: nil, answeredBy: nil)
        var picked = waiting
        picked.answer = .choice(index: 1)
        picked.answeredBy = .user
        var typed = waiting
        typed.answer = .text(text: "Neither: put it behind a flag on main")
        typed.answeredBy = .primary(sessionId: "p1")
        for (name, question) in [("waiting", waiting), ("picked", picked), ("typed", typed)] {
            try await shootAll("question-record-\(name)") { QuestionRecord(question: question) }
        }
    }

    @Test func drawsTheFailureCards() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("no profile")
            return
        }
        let key = SessionKey(hostId: "h1", sessionId: "s1")
        let accounts = [
            Account(accountId: "ops", provider: "claude", label: "ops@", configDir: nil, email: nil,
                    usage: [UsageWindow(window: "5h", usedPercent: 100, resetsAt: nil)]),
            Account(accountId: "work", provider: "claude", label: "work", configDir: nil, email: nil,
                    usage: [UsageWindow(window: "5h", usedPercent: 18, resetsAt: nil)]),
        ]
        let limit = Failure(id: 8, turnId: "t3", error: TurnError(class: .limitReached, message: "5-hour limit reached ∙ resets 3pm"),
                            prompt: "go", provider: "claude", accountId: "ops")
        let limitCard = FailureCard(limit, FailureCard.Context(
            status: .waitingForCapacity, retryAt: Timestamp.date("2026-12-06T15:00:00Z"), accounts: accounts,
            machine: "trash-can-01", canSignIn: true))
        let fatal = Failure(id: 9, turnId: "t4", error: TurnError(class: .fatal, message: "The model refused the request. It said the file was too large to read."),
                            count: 3, prompt: "go", provider: "claude", accountId: "work")
        let fatalCard = FailureCard(fatal, FailureCard.Context(status: .idle, accounts: accounts, machine: "trash-can-01",
                                                               canSignIn: true))
        try await shootAll("failure-limit") { FailureCardView(failure: limit, card: limitCard, fleet: fleet, key: key) }
        try await shootAll("failure-fatal") { FailureCardView(failure: fatal, card: fatalCard, fleet: fleet, key: key) }
    }

    @Test func drawsAFailedApprovalAndTheWaitForATurn() async throws {
        let approval = Approval(ApprovalTests.machine, authenticator: FakeAuthenticator()) { _, _ in
            throw HerderError.Local(detail: "trash-can-01 knows you by another passkey: iCloud Keychain. Approve with that one.")
        }
        await approval.approve()
        try await shootAll("approval-failed", layer: .sheet) {
            ApprovalSheet(approval: approval, teammates: ["Sam"], biometry: "Face ID", offersNewPasskey: true)
        }
        let load = TurnLoad(running: 2, max: 2, waiting: 1)
        try await shootAll("waiting-for-turn") { WaitingForCapacityNote(load: load, settings: {}) }
    }

    @Test func drawsTheSheets() async throws {
        let machine = Approval(ApprovalTests.machine, authenticator: FakeAuthenticator()) { _, _ in nil }
        try await shootAll("approve-machine", layer: .sheet) {
            ApprovalSheet(approval: machine, teammates: ["Sam", "Kim"], hubs: ["herder-hub-0"], biometry: "Face ID")
        }
        await machine.approve()
        try await shootAll("approve-machine-done", layer: .sheet) {
            ApprovalSheet(approval: machine, teammates: ["Sam", "Kim"], hubs: ["herder-hub-0"], biometry: "Face ID")
        }
        let login = Approval(ApprovalRequest(kind: .login, name: "trash-can-01", code: "K7Q4PD",
                                             fingerprint: ApprovalTests.fingerprint, hosts: ["10.0.4.21:7447"],
                                             login: .known(client: "herder-tui/0.33.0", address: "203.0.113.7",
                                                           route: .direct, startedAt: "2026-10-29T12:00:00Z")),
                             authenticator: FakeAuthenticator()) { _, _ in nil }
        let asked = try #require(Timestamp.date("2026-10-29T12:00:08Z"))
        try await shootAll("approve-login", layer: .sheet) {
            ApprovalSheet(approval: login, biometry: "Face ID", now: asked)
        }
        let relayed = Approval(ApprovalTests.login(.known(client: "herder-cli/0.33.0", address: nil, route: .hub,
                                                          startedAt: "2026-10-29T12:00:00Z")),
                               authenticator: FakeAuthenticator()) { _, _ in nil }
        try await shootAll("approve-login-hub", layer: .sheet) {
            ApprovalSheet(approval: relayed, biometry: "Face ID", now: asked)
        }
        var bridged = ApprovalTests.login(.known(client: "herder-web/0.34.0", address: "192.168.1.20", route: .direct,
                                                 startedAt: "2026-10-29T12:00:00Z", device: "cd", peer: "192.168.1.20:51234"))
        bridged.thisComputer = .init(origin: "https://app.herder.sh")
        let oneTap = Approval(bridged, authenticator: FakeAuthenticator()) { _, _ in nil }
        try await shootAll("approve-login-this-computer", layer: .sheet) {
            ApprovalSheet(approval: oneTap, biometry: "Touch ID", now: asked)
        }
        let old = Approval(ApprovalTests.login(.untold), authenticator: FakeAuthenticator()) { _, _ in nil }
        try await shootAll("approve-login-untold", layer: .sheet) { ApprovalSheet(approval: old, biometry: "Face ID") }
        try await shootAll("approve-login-failed", layer: .sheet) {
            LoginLookup(name: "trash-can-01",
                        problem: "Nothing waits to sign in with that code there. Check the code, or start the login again.") {}
        }
        let browser = Approval(ApprovalRequest(kind: .browser, name: "hub.example.test", code: "MNPA-QRRW",
                                               fingerprint: "", hosts: [],
                                               browser: .init(hostId: "hub", client: "Firefox on Linux",
                                                              expiresAt: "2026-10-29T12:10:00Z",
                                                              startedAt: "2026-10-29T12:00:00Z")),
                               authenticator: FakeAuthenticator()) { _, _ in nil }
        try await shootAll("approve-browser", layer: .sheet) {
            ApprovalSheet(approval: browser, biometry: "Face ID", now: asked)
        }
        await browser.approve()
        try await shootAll("approve-browser-done", layer: .sheet) { ApprovalSheet(approval: browser, biometry: "Face ID") }
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("no profile")
            return
        }
        try await shootAll("approve-browser-code", layer: .sheet) { BrowserApproveSheet(fleet: fleet) }
        let request = ActionRequest(hostId: "h", machine: "trash-can-01", request: ActionRequestTests.request("r"))
        let action = ActionApproval(request) { _ in }
        let now = Timestamp.date("2026-10-29T12:00:08Z")
        try await shootAll("action-request", layer: .sheet) {
            ActionRequestSheet(approval: action, biometry: "Face ID", now: now)
        }
    }

    /// The longest names these screens must survive, as the design gallery's stress shots: a
    /// 60-character session title, a command over long paths, a long machine name and address,
    /// and a 40-character account label. Each is `needs-you-stress-<what>-<device>-<scheme>.png`.
    @Test func drawsTheStressNames() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("no profile")
            return
        }
        let machine = "build-runner-eu-central-1-spot-instance-07"
        let session = SessionSummary(
            key: SessionKey(hostId: "h1", sessionId: "s1"),
            title: "Move the audit-log export onto the streaming writer and backfill",
            project: "siem", branch: "", machine: machine, state: .needsYou, activity: "", age: "now")
        let command = PendingRequest(
            requestId: "a1", session: session,
            kind: .approval(summary: "Bash: git -C ~/code/herder-sh/herder/crates/herder-store push origin feature/streaming-audit-log-export"),
            since: .now, age: "1m ago")
        try await shootAll("stress-command") { RequestCard(request: command, fleet: fleet, open: { _ in }) }
        try await shootAll("stress-command-compact") { RequestCard(request: command, fleet: fleet, open: { _ in }, compact: true) }
        let approval = Approval(ApprovalRequest(kind: .machine, name: machine, code: "K7Q4PD",
                                                fingerprint: ApprovalTests.fingerprint,
                                                hosts: ["build-runner-eu-central-1.internal.example.com:7447"]),
                                authenticator: FakeAuthenticator()) { _, _ in nil }
        try await shootAll("stress-approve-machine", layer: .sheet) {
            ApprovalSheet(approval: approval, teammates: ["Sam", "Kim"], biometry: "Face ID")
        }
        let request = ActionRequest(hostId: "h", machine: machine, request: ActionRequestTests.request("r"))
        try await shootAll("stress-action-request", layer: .sheet) {
            ActionRequestSheet(approval: ActionApproval(request) { _ in }, biometry: "Face ID",
                               now: Timestamp.date("2026-10-29T12:00:08Z"))
        }
        let accounts = [
            Account(accountId: "ops", provider: "claude", label: "ops", configDir: nil, email: nil,
                    usage: [UsageWindow(window: "5h", usedPercent: 100, resetsAt: nil)]),
            Account(accountId: "work", provider: "claude", label: "platform-oncall-rotation@example.com", configDir: nil,
                    email: nil, usage: [UsageWindow(window: "5h", usedPercent: 18, resetsAt: nil)]),
        ]
        let limit = Failure(id: 8, turnId: "t3", error: TurnError(class: .limitReached, message: "5-hour limit reached ∙ resets 3pm"),
                            prompt: "go", provider: "claude", accountId: "ops")
        let card = FailureCard(limit, FailureCard.Context(
            status: .waitingForCapacity, retryAt: Timestamp.date("2026-12-06T15:00:00Z"), accounts: accounts,
            machine: machine, canSignIn: true))
        try await shootAll("stress-failure-limit") {
            FailureCardView(failure: limit, card: card, fleet: fleet, key: SessionKey(hostId: "h1", sessionId: "s1"))
        }
    }

    @Test func drawsTheSignInCard() async throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("no profile")
            return
        }
        let failure = Failure(id: 7, turnId: "t2", error: TurnError(class: .auth, message: "Invalid API key · Please run /login"),
                              count: 2, prompt: "go", provider: "claude", accountId: "ops")
        let accounts = [
            Account(accountId: "ops", provider: "claude", label: "ops@", configDir: nil, email: nil, usage: [],
                    needsLogin: "2026-10-26T10:00:00Z"),
            Account(accountId: "work", provider: "claude", label: "work", configDir: nil, email: nil,
                    usage: [UsageWindow(window: "5h", usedPercent: 18, resetsAt: nil)]),
        ]
        let card = FailureCard(failure, FailureCard.Context(status: .needsLogin, held: 2, accounts: accounts,
                                                            machine: "trash-can-01", canSignIn: true))
        try await shootAll("failure-auth") {
            FailureCardView(failure: failure, card: card, fleet: fleet, key: SessionKey(hostId: "h1", sessionId: "s1"))
        }
    }

    private func shootAll(_ what: String, layer: Layer = .canvas, _ content: () -> some View) async throws {
        for (device, width) in Self.devices {
            for (scheme, colorScheme) in Self.schemes {
                try await shoot(content().environment(\.touchLayout, device == "iphone"), width: width, layer: layer,
                                scheme: colorScheme, named: "needs-you-\(what)-\(device)-\(scheme).png")
            }
        }
    }

    private func shoot(_ content: some View, width: Double, layer: Layer, scheme: ColorScheme, named name: String) async throws {
        let view = content
            .padding(16)
            .frame(width: width, alignment: .topLeading)
            .fixedSize(horizontal: false, vertical: true)
            .layer(layer)
            .environment(\.colorScheme, scheme)
            .environment(\.forcedColorScheme, nil)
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
