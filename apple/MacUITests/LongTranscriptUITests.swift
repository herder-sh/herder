import XCTest

/// A long session's transcript on the Mac, as its owner uses it.
///
/// Sending a message leaves the transcript showing its end, at once and without a scroll: the owner's transcript went blank after a send, its text back, at the end,
/// only once they scrolled. Each shape a send takes is tried a few times in a row: a prompt
/// delivered at once, one sent after scrolling up, a long one whose composer box collapses after
/// the send, one whose turn lays out rounds of work and folds them as it ends, and one queued
/// behind a running turn (shown in the transcript, then in the queue tray, then in the transcript
/// again as it runs). Drives the copy of the app at `HERDER_APP` on the demo fleet with its long
/// session (`fake_daemon --long`) through `HERDER_PAIR_LINK` and `HERDER_PASSKEY`, as
/// `scripts/test-mac-ui.sh` passes them on.
///
/// Scrolled up while a turn streams, by a little or to the top, the transcript stays where the
/// reader put it, until they press the arrow to the end: on the owner's iPhone, a session that
/// streams took them back to its end after their first 50 points.
@MainActor
final class LongTranscriptUITests: XCTestCase {
    /// The long demo session: a hundred finished turns.
    private static let session = "A long transcript"
    /// The long session's script for a turn of seven rounds of work, folded as it ends.
    private static let nextStep = "Next step."
    /// The same seven rounds, a second apart: what is sent meanwhile queues.
    private static let slowStep = "Next step, slowly."
    /// 300 rounds, 200 ms apart: a minute, which the scrolling is done within, before the turn
    /// ends and folds its rounds away.
    private static let stream = "Stream rounds."

    private var app: XCUIApplication!

    override func setUp() async throws {
        // Every shape is tried, to tell which ones go blank.
        continueAfterFailure = true
        let environment = ProcessInfo.processInfo.environment
        let path = try XCTUnwrap(environment["HERDER_APP"], "needs HERDER_APP")
        app = XCUIApplication(url: URL(fileURLWithPath: path))
        app.launchEnvironment["HERDER_PROFILE"] = "ui-tests-\(UUID().uuidString)"
        app.launchEnvironment["HERDER_FAKE_FLEET"] = try XCTUnwrap(environment["HERDER_PAIR_LINK"], "needs HERDER_PAIR_LINK")
        app.launchEnvironment["HERDER_FAKE_PASSKEY"] = try XCTUnwrap(environment["HERDER_PASSKEY"], "needs HERDER_PASSKEY")
        app.launch()
    }

    override func tearDown() async throws {
        app?.terminate()
    }

    func testSendingKeepsTheEndOfALongTranscriptInView() throws {
        zoom()
        try open(Self.session)
        // Opened on a fresh profile, the session shows its latest events while its journal
        // replays: the first send comes during that.
        XCTAssertTrue(rounds.firstMatch.waitForExistence(timeout: 30), "no rounds in the long session")

        for i in 1...3 {
            let text = tagged("delivered \(i)")
            send(text)
            expectEnd("delivered at the end, send \(i)", newest: message(text))
        }
        for i in 1...3 {
            scrollUp()
            let text = tagged("delivered after scrolling up \(i)")
            send(text)
            expectEnd("delivered after scrolling up, send \(i)", newest: message(text))
        }
        for i in 1...2 {
            // Many lines in the box, which collapses as it sends.
            let text = tagged("long \(i)") + String(repeating: " Cap the retries and persist before acking.", count: 20)
            send(text)
            expectEnd("a long prompt, send \(i)", newest: message(text))
        }
        for i in 1...3 {
            send(Self.nextStep)
            expectEnd("a turn of work at the end, send \(i)", newest: lastRound, afterTurn: true)
        }
        for i in 1...2 {
            scrollUp()
            send(Self.nextStep)
            expectEnd("a turn of work after scrolling up, send \(i)", newest: lastRound, afterTurn: true)
        }
        for i in 1...2 {
            send(Self.slowStep)
            let text = tagged("queued \(i)")
            send(text)
            expectEnd("queued behind a turn, send \(i)", newest: roundInView)
            // The turn ends and the queued prompt runs: back in the transcript, at its end.
            expectEnd("queued behind a turn, run \(i)", newest: message(text), afterTurn: true)
        }
    }

    func testScrollingUpWhileATurnStreamsKeepsTheReadersPlace() throws {
        zoom()
        try open(Self.session)
        XCTAssertTrue(rounds.firstMatch.waitForExistence(timeout: 30), "no rounds in the long session")
        send(Self.stream)
        let pill = app.buttons["transcript-new"]
        // The turn streams: its rounds come, followed at the end.
        XCTAssertTrue(app.buttons["Interrupt"].firstMatch.waitForExistence(timeout: 10), "the turn did not start")
        Thread.sleep(forTimeInterval: 2)

        // A little up, as a hand does, ten points at a time through the first few lines, where
        // each round that came took the owner back to the end; then to the top.
        let scrolls: [(String, () -> Void)] = [
            ("a little up", { [transcript] in for _ in 0..<12 { transcript.scroll(byDeltaX: 0, deltaY: 10) } }),
            ("at the top", { [transcript] in transcript.scroll(byDeltaX: 0, deltaY: 100_000) }),
        ]
        for (shape, scroll) in scrolls {
            scroll()
            Thread.sleep(forTimeInterval: 0.5)
            let inView = app.textViews.allElementsBoundByIndex.first {
                $0.isHittable && transcript.frame.contains($0.frame.origin)
            }
            guard let reading = inView else {
                XCTFail("\(shape): nothing to read after scrolling up")
                continue
            }
            let frame = reading.frame
            Thread.sleep(forTimeInterval: 3)
            XCTAssertTrue(reading.exists && reading.isHittable, "\(shape): what the reader read left the view")
            XCTAssertEqual(reading.frame.minY, frame.minY, accuracy: 1, "\(shape): the transcript moved under the reader")
            XCTAssertTrue(pill.exists, "\(shape): no arrow to the end while scrolled up")
            attachScreenshot("streaming, scrolled \(shape)")
        }

        // The pill takes them back to the end, which follows again.
        pill.click()
        XCTAssertTrue(pill.waitForNonExistence(timeout: 5))
        Thread.sleep(forTimeInterval: 1)
        XCTAssertTrue(lastRound().isHittable, "the arrow did not take the reader to the end")
        // The next test sends in the same session: not behind this turn.
        XCTAssertTrue(app.buttons["Interrupt"].firstMatch.waitForNonExistence(timeout: 90), "the turn did not end")
    }

    // MARK: Helpers

    private var transcript: XCUIElement { app.descendants(matching: .any)["transcript"].firstMatch }
    private var composer: XCUIElement { app.descendants(matching: .any)["composer"].firstMatch }
    private var rounds: XCUIElementQuery { app.textViews.matching(NSPredicate(format: "value BEGINSWITH 'Round '")) }

    /// The newest round of work the transcript holds.
    private func lastRound() -> XCUIElement {
        rounds.element(boundBy: max(rounds.count - 1, 0))
    }

    /// A round of work in view, else the newest one: the transcript is not blank while the
    /// turn runs, its prompt gone to the queue tray.
    private func roundInView() -> XCUIElement {
        rounds.allElementsBoundByIndex.last { $0.isHittable } ?? lastRound()
    }

    /// The message that says `text`.
    private func message(_ text: String) -> () -> XCUIElement {
        { [app] in app!.textViews.matching(NSPredicate(format: "value == %@", text)).firstMatch }
    }

    /// `text` with a word of this run's own, so the transcript's copies from earlier runs and
    /// sends don't answer for it.
    private func tagged(_ text: String) -> String {
        "\(text) \(UUID().uuidString.prefix(8).lowercased())"
    }

    /// Zooms the window to the screen: a session pane as tall as a person's, rather than a few
    /// lines between the header and the composer.
    private func zoom() {
        let window = app.windows.firstMatch
        XCTAssertTrue(window.waitForExistence(timeout: 30))
        app.menuBars.menuBarItems["Window"].click()
        let zoom = app.menuBars.menuItems["Zoom"]
        if zoom.waitForExistence(timeout: 2) { zoom.click() } else { app.typeKey(.escape, modifierFlags: []) }
    }

    private func open(_ session: String) throws {
        let row = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", ", \(session),")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 30), "\(session) is not on the Board")
        let titles = app.staticTexts.matching(NSPredicate(format: "label == %@", session))
        let onBoard = titles.count
        // The Board reorders its rows as the machines report: click once the row stays put.
        for _ in 0..<3 where titles.count <= onBoard {
            settle(row)
            row.click()
            _ = transcript.waitForExistence(timeout: 5)
            for _ in 0..<20 where titles.count <= onBoard { Thread.sleep(forTimeInterval: 0.25) }
        }
        try XCTSkipUnless(titles.count > onBoard, "\(session) did not open")
        XCTAssertTrue(composer.waitForExistence(timeout: 15))
    }

    /// Waits, up to five seconds, until `element` stays where it is for half a second.
    private func settle(_ element: XCUIElement) {
        var last = element.frame
        for _ in 0..<10 {
            Thread.sleep(forTimeInterval: 0.5)
            let now = element.frame
            if now == last { return }
            last = now
        }
    }

    private func send(_ text: String) {
        composer.click()
        composer.typeText(text)
        app.typeKey(.return, modifierFlags: [])
    }

    /// Scrolls the transcript a long way up, as a reader going back over the session does.
    private func scrollUp() {
        for _ in 0..<4 { transcript.scroll(byDeltaX: 0, deltaY: 2000) }
        Thread.sleep(forTimeInterval: 0.5)
    }

    /// Fails unless `newest` shows in the transcript, above the composer, within three seconds
    /// of the send (or, with `afterTurn`, of the turn running ending), without a scroll.
    /// On a failure, scrolls a little, as the owner did, and says whether that brought it back.
    private func expectEnd(_ shape: String, newest: () -> XCUIElement, afterTurn: Bool = false) {
        if afterTurn {
            // The turn's Interrupt button goes as it ends, its queue run.
            _ = app.buttons["Interrupt"].firstMatch.waitForNonExistence(timeout: 30)
        }
        if shows(newest, within: 3) {
            // The first send of each shape, to show what the reader saw.
            if shape.hasSuffix("send 1") { attachScreenshot(shape) }
            return
        }
        let inView = app.textViews.allElementsBoundByIndex.filter { $0.isHittable && transcript.frame.intersects($0.frame) }
        attachScreenshot("\(shape), blank")
        transcript.scroll(byDeltaX: 0, deltaY: -10)
        let afterScroll = shows(newest, within: 2)
        XCTFail("""
            \(shape): the end of the transcript is not in view 3 s after the send \
            (\(inView.isEmpty ? "blank: no text in view" : "\(inView.count) texts in view, not the newest")); \
            \(afterScroll ? "it shows after a scroll" : "not even after a scroll")
            """)
        // The next send starts from the end, as after the owner's scroll.
        for _ in 0..<4 { transcript.scroll(byDeltaX: 0, deltaY: -5000) }
        Thread.sleep(forTimeInterval: 0.5)
    }

    private func attachScreenshot(_ name: String) {
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = name
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }

    private func shows(_ element: () -> XCUIElement, within seconds: TimeInterval) -> Bool {
        let deadline = Date().addingTimeInterval(seconds)
        repeat {
            let element = element()
            if element.exists && element.isHittable && element.frame.minY < composer.frame.minY
                && element.frame.maxY > transcript.frame.minY {
                return true
            }
            Thread.sleep(forTimeInterval: 0.1)
        } while Date() < deadline
        return false
    }
}
