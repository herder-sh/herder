import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing
#if os(macOS)
import AppKit

/// Draws a multi-select question's card, a box per choice and Submit, as the app's dark
/// appearance shows it, and attaches it; with `HERDER_SCREENSHOT_DIR` set, also writes it there
/// as `multi-select-card.png`.
@MainActor struct RequestCardScreenshotTests {
    @Test func drawsAMultiSelectCard() throws {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            Issue.record("no profile")
            return
        }
        let session = SessionSummary(
            key: SessionKey(hostId: "h1", sessionId: "s1"), title: "Run checkout e2e in more browsers",
            project: "web", branch: "", machine: "laptop", state: .needsYou, activity: "", age: "now")
        let text = """
            Which browsers should the checkout suite also run in?

            - **WebKit (Recommended)**: Safari's engine, where most checkout bugs were reported
            - **Firefox**: Desktop Firefox
            - **Mobile Safari**: iPhone viewport on WebKit
            """
        let request = PendingRequest(
            requestId: "q1", session: session,
            kind: .question(text: text, choices: ["WebKit (Recommended)", "Firefox", "Mobile Safari"], multiSelect: true),
            since: .now, age: "2m ago")
        // In a hosting view, not an ImageRenderer, which draws the question's text view (an
        // AppKit view) as a placeholder.
        let host = try hosted(RequestCard(request: request, fleet: fleet, answersInComposer: true),
                              width: 460, height: nil)
        #expect(host.bounds.width >= 460)
        let png = try snapshot(host)
        Attachment.record(png, named: "multi-select-card.png")
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent("multi-select-card.png"))
        }
    }

    /// An agent's `request_secret` as the card shows it with a long hint and the warning that it
    /// replaces a value, with a short hint, and squeezed to the height a pinned card has with the
    /// keyboard up; as wide as on the Mac and on an iPhone. Drawn before the card asks the machine
    /// for its hub, which this test has none of; with `HERDER_SCREENSHOT_DIR` set, each is written
    /// there as `request-secret-<case>-<mac|iphone>.png`.
    @Test(arguments: RequestCardScreenshotCase.allCases, [460.0, 358.0])
    func drawsARequestSecretCard(_ shown: RequestCardScreenshotCase, width: Double) throws {
        let host = try hosted(secretCard(shown), width: width, height: shown.height)
        let png = try snapshot(host)
        let name = "request-secret-\(shown)-\(width < 400 ? "iphone" : "mac").png"
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }

    /// Short of room, the hint gives way and the value field and Paste, which turns into Store
    /// once there is a value, stay in full view: the one thing the card is for can never be
    /// scrolled out of sight.
    @Test func keepsTheValueFieldAndPasteInViewWhenShortOfRoom() throws {
        let host = try hosted(secretCard(.cramped), width: 358, height: RequestCardScreenshotCase.cramped.height)
        let views = Self.subviews(of: host)
        // Paste, drawn by the system with no view of its own, shares the field's row.
        let field = try #require(views.first { $0 is NSSecureTextField }, "the card has no value field")
        #expect(Self.inFullView(field, in: host), "the value field is cut off or scrolled out of view")
    }

    /// A question pinned above a session's composer: long with four choices that say what they
    /// mean, short, multi-select with Submit, and the long ones squeezed to the room a pinned
    /// card has over a long transcript and with the keyboard up; as wide as on the Mac and on an
    /// iPhone. With `HERDER_SCREENSHOT_DIR` set, each is written there as
    /// `question-<case>-<mac|iphone>.png`.
    @Test(arguments: QuestionCardCase.allCases, [460.0, 358.0])
    func drawsAQuestionCard(_ shown: QuestionCardCase, width: Double) throws {
        let host = try hosted(questionCard(shown), width: width, height: shown.height(width))
        let png = try snapshot(host)
        let name = "question-\(shown)-\(width < 400 ? "iphone" : "mac").png"
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }

    /// Short of room, a long question's text gives way to a few lines that scroll, and the
    /// choices stay in full view: the only thing scrolled is the question's text.
    @Test(arguments: [460.0, 358.0])
    func keepsEveryChoiceInViewWhenShortOfRoom(width: Double) throws {
        let host = try hosted(questionCard(.squeezed), width: width, height: QuestionCardCase.squeezed.height(width))
        let clipped = Self.clippedScrolls(in: host)
        #expect(!clipped.isEmpty, "nothing scrolls: the question was not long enough to test")
        for scroll in clipped {
            let text = try #require(Self.subviews(of: scroll).first { $0 is NSTextView }, "a scroll holds no question text")
            let document = try #require(scroll.documentView)
            #expect(document.frame.height <= text.frame.height + 1, "the choices scroll with the question's text")
        }
        #expect(try Self.questionLinesShown(in: host) >= 3, "the question shows fewer than three lines")
    }

    /// With even less room, the choices scroll too, in a scroll of their own that shows at least
    /// two of them, and the question's text still shows three lines.
    @Test(arguments: [460.0, 358.0])
    func keepsTheQuestionAndChoicesInViewWhenCramped(width: Double) throws {
        let host = try hosted(questionCard(.cramped), width: width, height: QuestionCardCase.cramped.height(width))
        let choices = try #require(Self.clippedScrolls(in: host).first { scroll in
            !Self.subviews(of: scroll).contains { $0 is NSTextView }
        }, "the choices have no scroll of their own")
        #expect(choices.contentView.bounds.height >= 2 * 36 + 6, "fewer than two choices show")
        #expect(try Self.questionLinesShown(in: host) >= 3, "the question shows fewer than three lines")
    }

    private func questionCard(_ shown: QuestionCardCase) throws -> some View {
        try RequestCard(request: shown.request, fleet: fleet(), showsSession: false, answersInComposer: true)
    }

    /// How many lines of the question's text show: the first text view's height, cut to the
    /// scroll it is in, over its line height.
    private static func questionLinesShown(in host: NSView) throws -> Int {
        let text = try #require(subviews(of: host).first { $0 is NSTextView } as? NSTextView, "no question text")
        var shown = host.convert(text.bounds, from: text)
        var ancestor = text.superview
        while let view = ancestor, view !== host {
            if view is NSClipView { shown = shown.intersection(host.convert(view.bounds, from: view)) }
            ancestor = view.superview
        }
        shown = shown.intersection(host.bounds)
        let font = try #require(text.font ?? text.textStorage?.attribute(.font, at: 0, effectiveRange: nil) as? NSFont)
        let line = NSLayoutManager().defaultLineHeight(for: font)
        return shown.isNull ? 0 : Int(shown.height / line)
    }

    /// The scroll views in `host` whose content is taller than they show.
    private static func clippedScrolls(in host: NSView) -> [NSScrollView] {
        subviews(of: host).compactMap { $0 as? NSScrollView }.filter { scroll in
            (scroll.documentView?.frame.height ?? 0) > scroll.contentView.bounds.height + 1
        }
    }

    /// The Mac's sheet for a `request_secret`, as the card's expand button opens it: with a long
    /// hint and the warning that it replaces a value, with a short hint, and with a multi-line
    /// value pasted; with `HERDER_SCREENSHOT_DIR` set, each is written there as
    /// `request-secret-sheet-<case>.png`.
    @Test(arguments: SecretSheetCase.allCases)
    func drawsTheSecretSheet(_ shown: SecretSheetCase) throws {
        let sheet = try SecretSheetHarness(fleet: fleet(), shown: shown)
        let host = try hosted(sheet.view)
        let png = try snapshot(host)
        let name = "request-secret-sheet-\(shown).png"
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }

    /// The sheet opens with the value field taking keys, so the value goes in without a click.
    @Test func focusesTheValueFieldWhenTheSheetOpens() async throws {
        let sheet = try SecretSheetHarness(fleet: fleet(), shown: .short)
        let host = try hosted(sheet.view, key: true)
        let field = try #require(Self.subviews(of: host).first { $0 is NSSecureTextField } as? NSSecureTextField)
        try await Self.settle { field.currentEditor() != nil }
        #expect(field.currentEditor() != nil, "the value field is not first responder")
        #expect(host.window?.firstResponder === field.currentEditor())
    }

    /// ⌘V puts the pasteboard's text in whole, its newlines too, which a secure field drops.
    @Test func pastesAMultiLineValueWithCommandV() async throws {
        let pasteboard = NSPasteboard.withUniqueName()
        defer { pasteboard.releaseGlobally() }
        pasteboard.clearContents()
        pasteboard.setString(SecretSheetCase.pem, forType: .string)
        let sheet = try SecretSheetHarness(fleet: fleet(), shown: .short, pasteboard: pasteboard)
        let host = try hosted(sheet.view, key: true)
        try Self.press("v", modifiers: .command, in: host)
        try await Self.settle { sheet.box.value.text == SecretSheetCase.pem }
        #expect(sheet.box.value.text == SecretSheetCase.pem)
        host.layoutSubtreeIfNeeded()
        #expect(!Self.subviews(of: host).contains { $0 is NSSecureTextField }, "the pasted lines show as a secure field")
    }

    /// Esc closes the sheet without answering: the request stays pending.
    @Test func closesWithEscapeWithoutAnswering() async throws {
        let fleet = try self.fleet()
        let sheet = SecretSheetHarness(fleet: fleet, shown: .short)
        sheet.box.value = SecretInput(text: "npm_abc")
        let host = try hosted(sheet.view, key: true)
        try Self.press("\u{1b}", keyCode: 53, in: host)
        try await Self.settle { sheet.box.closed > 0 }
        #expect(sheet.box.closed == 1)
        #expect(fleet.refusals[RequestCardScreenshotCase.short.request.session.key] == nil, "Esc tried to answer")
        #expect(sheet.box.value.text == "npm_abc")
    }

    /// Return stores the value: here, with no hub to take it, the machine's refusal shows and
    /// the sheet stays open.
    @Test func storesWithReturn() async throws {
        let fleet = try self.fleet()
        let sheet = SecretSheetHarness(fleet: fleet, shown: .short)
        sheet.box.value = SecretInput(text: "npm_abc")
        let host = try hosted(sheet.view, key: true)
        let key = RequestCardScreenshotCase.short.request.session.key
        try Self.press("\r", keyCode: 36, in: host)
        try await Self.settle { fleet.refusals[key] != nil }
        #expect(fleet.refusals[key] != nil, "Return did not store")
        #expect(sheet.box.closed == 0)
    }

    /// Sends a key down as the keyboard would, to the window `host` is in.
    private static func press(
        _ characters: String, keyCode: UInt16 = 9, modifiers: NSEvent.ModifierFlags = [], in host: NSView
    ) throws {
        let window = try #require(host.window)
        let event = try #require(NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: 0,
            windowNumber: window.windowNumber, context: nil, characters: characters,
            charactersIgnoringModifiers: characters, isARepeat: false, keyCode: keyCode))
        window.sendEvent(event)
    }

    /// Lets SwiftUI and AppKit catch up until `done`, for at most a second.
    private static func settle(_ done: () -> Bool) async throws {
        for _ in 0..<100 where !done() {
            try await Task.sleep(for: .milliseconds(10))
        }
    }

    private func fleet() throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw ProfileUnavailable()
        }
        return fleet
    }

    /// Whether all of `view` shows: inside `host` and every scroll view it is in.
    private static func inFullView(_ view: NSView, in host: NSView) -> Bool {
        var ancestor = view.superview
        while let clip = ancestor, clip !== host {
            if clip is NSClipView, !clip.bounds.contains(clip.convert(view.bounds, from: view)) { return false }
            ancestor = clip.superview
        }
        return host.bounds.contains(host.convert(view.bounds, from: view))
    }

    private static func subviews(of view: NSView) -> [NSView] {
        view.subviews + view.subviews.flatMap(subviews(of:))
    }

    private func secretCard(_ shown: RequestCardScreenshotCase) throws -> some View {
        try RequestCard(request: shown.request, fleet: fleet())
    }

    private struct ProfileUnavailable: Error {}

    /// `card` `width` points wide, as the app's dark appearance shows it, hosted in a window, as
    /// the field and Paste are AppKit's; `height` tall, else as tall as it fits.
    private func hosted(_ card: some View, width: Double, height: CGFloat?) throws -> NSHostingView<AnyView> {
        try hosted(
            card
                .frame(width: width)
                .frame(height: height, alignment: .bottom)
                .padding(20)
                .background(Theme.canvas)
                .environment(\.touchLayout, width < 400))
    }

    /// `view` as the app's dark appearance shows it, in a window of its own size; `key`, that
    /// window takes keys, as a sheet does.
    private func hosted(_ view: some View, key: Bool = false) throws -> NSHostingView<AnyView> {
        let host = NSHostingView(rootView: AnyView(view.environment(\.colorScheme, .dark)))
        host.appearance = NSAppearance(named: .darkAqua)
        host.frame = NSRect(origin: .zero, size: host.fittingSize)
        let window = KeyWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        if key { window.makeKeyAndOrderFront(nil) }
        host.layoutSubtreeIfNeeded()
        return host
    }

    /// A borderless window that can take keys, as a sheet's can.
    private final class KeyWindow: NSWindow {
        override var canBecomeKey: Bool { true }
    }

    private func snapshot(_ host: NSView) throws -> Data {
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        return try #require(rep.representation(using: .png, properties: [:]))
    }
}

/// The Mac's secret sheet for a test, with the value and whether it closed kept where the test
/// reads them.
@MainActor struct SecretSheetHarness {
    @Observable final class Box {
        var value = SecretInput()
        var picked: String?
        var closed = 0
    }

    let box = Box()
    let fleet: Fleet
    let shown: SecretSheetCase
    var pasteboard = NSPasteboard.general

    init(fleet: Fleet, shown: SecretSheetCase, pasteboard: NSPasteboard = .general) {
        self.fleet = fleet
        self.shown = shown
        self.pasteboard = pasteboard
        if shown == .pasted { box.value = SecretInput(text: SecretSheetCase.pem) }
    }

    var view: some View {
        let box = box
        let request = shown.card.request
        return SecretRequestAsk(
            request: request, fleet: fleet, secret: shown.card.secret,
            picked: Binding(get: { box.picked }, set: { box.picked = $0 }),
            value: Binding(get: { box.value }, set: { box.value = $0 }),
            context: AnyView(EmptyView()), close: { box.closed += 1 }, pasteboard: pasteboard
        )
        .modifier(SecretSheetFrame())
    }
}

/// The Mac's secret sheets the screenshot tests draw: a long hint that replaces a value, a short
/// hint, and a PEM key pasted.
enum SecretSheetCase: String, CaseIterable, CustomStringConvertible {
    case long, short, pasted
    var description: String { rawValue }

    var card: RequestCardScreenshotCase { self == .short ? .short : .long }

    static let pem = "-----BEGIN PRIVATE KEY-----\n"
        + String(repeating: "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC7\n", count: 26)
        + "-----END PRIVATE KEY-----\n"
}
#endif

/// The `request_secret` cards the screenshot tests draw: a long hint with the warning that it
/// replaces a value, a short hint, and the long one squeezed to the height a pinned card has with
/// the keyboard up.
enum RequestCardScreenshotCase: String, CaseIterable, CustomStringConvertible {
    case long, short, cramped
    var description: String { rawValue }

    /// The height the card gets; `nil` for as tall as it wants.
    var height: CGFloat? { self == .cramped ? 230 : nil }

    var secret: SecretRequest {
        switch self {
        case .short:
            SecretRequest(set: "homelab", name: "NPM_TOKEN", description: "npm automation token", replaces: false)
        case .long, .cramped:
            SecretRequest(
                set: "homelab", name: "CF_HOMELAB_ACCESS_TOKEN",
                description: "Cloudflare API token, Zone DNS edit on homelab.dev. "
                    + "https://dash.cloudflare.com/profile/api-tokens → Create Token → Edit zone DNS → homelab.dev",
                replaces: true)
        }
    }

    var request: PendingRequest {
        let session = SessionSummary(
            key: SessionKey(hostId: "h1", sessionId: "s1"), title: "Point homelab DNS at the new ingress",
            project: "homelab", branch: "", machine: "devbox", state: .needsYou, activity: "", age: "now")
        var request = PendingRequest(
            requestId: "secret-1", session: session,
            kind: .approval(summary: "Supply the secret \(secret.name) in \(secret.set)"),
            since: .now, age: "1m ago")
        request.secretRequest = secret
        return request
    }
}

/// The questions the screenshot tests draw: a long one with four choices that say what they
/// mean, a short one, a multi-select one with Submit; the long one squeezed to the room a pinned
/// card has over a long transcript, and the multi-select one cramped to the room it has with the
/// keyboard up.
enum QuestionCardCase: String, CaseIterable, CustomStringConvertible {
    case long, short, multiSelect = "multi-select", squeezed, cramped
    var description: String { rawValue }

    /// The height the card gets `width` points wide; `nil` for as tall as it wants.
    func height(_ width: Double) -> CGFloat? {
        switch self {
        case .squeezed: width < 400 ? 470 : 420
        case .cramped: 310
        case .long, .short, .multiSelect: nil
        }
    }

    var request: PendingRequest {
        let session = SessionSummary(
            key: SessionKey(hostId: "h1", sessionId: "s1"), title: "Apple Watch voice session mock design",
            project: "herder", branch: "", machine: "devbox", state: .needsYou, activity: "", age: "now")
        let long = """
            The Watch app can talk to the daemon through the iPhone app (WatchConnectivity), with no \
            server or protocol changes. Notifications and the widget need an Apple push relay on the \
            hub, which is its own piece of work, and a complication needs the timeline the widget \
            already builds. Recording on the Watch and sending the audio to the phone works offline, \
            but transcribing it there needs the phone in reach.

            Which should the first version ship?
            """
        let choices = """

            - **Phone relay only (Recommended)**: Ship the voice session through the phone; no hub work
            - **Phone relay and push**: Also build the push relay, so the Watch wakes on a question
            - **Standalone Watch app**: The Watch talks to the hub over Wi-Fi or cellular itself
            - **Mock only**: A clickable mock in the Mac app, to decide before building anything
            """
        let labels = ["Phone relay only (Recommended)", "Phone relay and push", "Standalone Watch app", "Mock only"]
        let kind: PendingRequest.Kind = switch self {
        case .long, .squeezed:
            .question(text: long + choices, choices: labels, multiSelect: false)
        case .short:
            .question(text: "Which heading level should the API page use?",
                      choices: ["h2 under Reference", "h1, its own page"], multiSelect: false)
        case .multiSelect, .cramped:
            .question(text: long.replacingOccurrences(of: "Which should the first version ship?",
                                                      with: "Which should the first version include?") + choices,
                      choices: labels, multiSelect: true)
        }
        var request = PendingRequest(requestId: "q-\(rawValue)", session: session, kind: kind, since: .now, age: "26m")
        request.step = PendingRequest.Step(number: 1, of: 2)
        return request
    }
}
