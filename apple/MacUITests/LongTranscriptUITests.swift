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
    /// 900 rounds, 200 ms apart: three minutes, which the scrolling is done within, before the
    /// turn ends and folds its rounds away. On CI each small scroll takes seconds: twelve of
    /// them outlasted a minute, and the fold moved what the test read.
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
        app.launchEnvironment["HERDER_REPRO"] = environment["HERDER_REPRO"] ?? ""
        app.launch()
    }

    override func tearDown() async throws {
        app?.terminate()
    }

    /// #1514: a whole streamed turn, as the runs that froze had before them.
    func testReproAStream() throws {
        zoom()
        try open(Self.session)
        XCTAssertTrue(rounds.firstMatch.waitForExistence(timeout: 30), "no rounds in the long session")
        send(Self.stream)
        XCTAssertTrue(app.buttons["Interrupt"].firstMatch.waitForExistence(timeout: 10), "the turn did not start")
        XCTAssertTrue(app.buttons["Interrupt"].firstMatch.waitForNonExistence(timeout: 120), "the turn did not end")
        Thread.sleep(forTimeInterval: 2)
    }

    /// #1514: the steps up to the scroll that froze.
    func testReproFreeze() throws {
        zoom()
        try open(Self.session)
        XCTAssertTrue(rounds.firstMatch.waitForExistence(timeout: 30), "no rounds in the long session")
        for i in 1...3 {
            let text = tagged("delivered \(i)")
            send(text)
            expectEnd("delivered at the end, send \(i)", inView: { self.shows(self.message(text), within: $0) })
        }
        for i in 1...1 {
            scrollUp()
            let text = tagged("delivered after scrolling up \(i)")
            send(text)
            expectEnd("delivered after scrolling up, send \(i)", inView: { self.shows(self.message(text), within: $0) })
        }
        scrollUp()
        XCTAssertTrue(composer.exists)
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
            expectEnd("delivered at the end, send \(i)", inView: { self.shows(self.message(text), within: $0) })
        }
        for i in 1...3 {
            scrollUp()
            let text = tagged("delivered after scrolling up \(i)")
            send(text)
            expectEnd("delivered after scrolling up, send \(i)", inView: { self.shows(self.message(text), within: $0) })
        }
        for i in 1...2 {
            // Many lines in the box, which collapses as it sends.
            let text = tagged("long \(i)") + String(repeating: " Cap the retries and persist before acking.", count: 20)
            send(text)
            expectEnd("a long prompt, send \(i)", inView: { self.shows(self.message(text), within: $0) })
        }
        for i in 1...3 {
            send(Self.nextStep)
            expectEnd("a turn of work at the end, send \(i)", inView: { self.shows(self.lastRound, within: $0) }, afterTurn: true)
        }
        for i in 1...2 {
            scrollUp()
            send(Self.nextStep)
            expectEnd("a turn of work after scrolling up, send \(i)", inView: { self.shows(self.lastRound, within: $0) }, afterTurn: true)
        }
        for i in 1...2 {
            send(Self.slowStep)
            let text = tagged("queued \(i)")
            send(text)
            expectEnd("queued behind a turn, send \(i)", inView: { self.roundsShow(within: $0) })
            // The turn ends and the queued prompt runs: back in the transcript, at its end.
            expectEnd("queued behind a turn, run \(i)", inView: { self.shows(self.message(text), within: $0) }, afterTurn: true)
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
        // At the end, the rounds stream in view and the arrow stays gone. Any round in view,
        // not the last the query lists: the lazy stack lists a handful, in no set order, and a
        // round comes every 200 ms, faster than they can be asked for one by one.
        XCTAssertTrue(roundsShow(within: 10), "the arrow did not take the reader to the end")
        XCTAssertFalse(pill.exists, "the transcript left its end again")
        // The next test sends in the same session: not behind this turn. Waits for the turn to end
        // rather than click Interrupt: on CI that click waited over a minute, while rounds streamed
        // in, and failed once the turn had ended and taken the button with it.
        XCTAssertTrue(app.buttons["Interrupt"].firstMatch.waitForNonExistence(timeout: 240), "the turn did not end")
    }

    // MARK: Helpers

    private var transcript: XCUIElement { app.descendants(matching: .any)["transcript"].firstMatch }
    private var composer: XCUIElement { app.descendants(matching: .any)["composer"].firstMatch }
    private var rounds: XCUIElementQuery { app.textViews.matching(NSPredicate(format: "value BEGINSWITH 'Round '")) }

    /// The newest round of work the transcript holds.
    private func lastRound() -> XCUIElement {
        rounds.element(boundBy: max(rounds.count - 1, 0))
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
        Thread.sleep(forTimeInterval: 1)
        // A window wider than the screen stays so through Zoom, its right side, with Interrupt,
        // off the screen: Move & Resize > Fill, fn-⌃F, puts all of it on the screen.
        let screen = app.menuBars.firstMatch.frame
        if !screen.isEmpty, window.frame.minX < screen.minX || window.frame.maxX > screen.maxX {
            app.typeKey("f", modifierFlags: [.function, .control])
            Thread.sleep(forTimeInterval: 1)
        }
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

    /// Fails unless `inView` finds the newest in the transcript, above the composer, within three seconds
    /// of the send (or, with `afterTurn`, of the turn running ending), without a scroll.
    /// On a failure, scrolls a little, as the owner did, and says whether that brought it back.
    private func expectEnd(_ shape: String, inView: (TimeInterval) -> Bool, afterTurn: Bool = false) {
        if afterTurn {
            // The turn's Interrupt button goes as it ends, its queue run.
            _ = app.buttons["Interrupt"].firstMatch.waitForNonExistence(timeout: 30)
        }
        if inView(3) {
            // The first send of each shape, to show what the reader saw.
            if shape.hasSuffix("send 1") { attachScreenshot(shape) }
            return
        }
        let texts = (try? transcript.snapshot()).map { snapshot in
            Self.texts(in: snapshot).filter { $0.frame.intersects(snapshot.frame) }.count
        } ?? 0
        attachScreenshot("\(shape), blank")
        transcript.scroll(byDeltaX: 0, deltaY: -10)
        let afterScroll = inView(2)
        XCTFail("""
            \(shape): the end of the transcript is not in view 3 s after the send \
            (\(texts == 0 ? "blank: no text in view" : "\(texts) texts in view, not the newest")); \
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

    /// Whether a round shows between the transcript's top and the composer, within `seconds`.
    /// From one snapshot of the transcript at a time: its rows asked for one by one, a second
    /// apiece while rounds stream in five a second, each answered for another moment, and the
    /// rows in view had left it by the time they were asked.
    private func roundsShow(within seconds: TimeInterval) -> Bool {
        let bottom = composer.frame.minY
        let deadline = Date().addingTimeInterval(seconds)
        repeat {
            if let snapshot = try? transcript.snapshot() {
                let top = snapshot.frame.minY
                if Self.rounds(in: snapshot).contains(where: { $0.frame.maxY > top && $0.frame.minY < bottom }) {
                    return true
                }
            }
            Thread.sleep(forTimeInterval: 0.1)
        } while Date() < deadline
        return false
    }

    /// The text views in `snapshot`.
    private static func texts(in snapshot: XCUIElementSnapshot) -> [XCUIElementSnapshot] {
        (snapshot.elementType == .textView ? [snapshot] : []) + snapshot.children.flatMap { texts(in: $0) }
    }

    /// The rounds of work in `snapshot`.
    private static func rounds(in snapshot: XCUIElementSnapshot) -> [XCUIElementSnapshot] {
        let round = snapshot.elementType == .textView && (snapshot.value as? String)?.hasPrefix("Round ") == true
        return (round ? [snapshot] : []) + snapshot.children.flatMap { rounds(in: $0) }
    }

    private func shows(_ element: () -> XCUIElement, within seconds: TimeInterval) -> Bool {
        let deadline = Date().addingTimeInterval(seconds)
        repeat {
            // By its frame, not `isHittable`: a row just added, drawn at the end (the screenshot
            // of a failure showed it there), stayed unhittable to Accessibility until a scroll.
            // A row the lazy stack hasn't drawn has no element, so a blank view still fails. From
            // a snapshot: a row that scrolled away between asking whether it exists and where it
            // is failed the test on XCUITest's own error.
            let frame = (try? element().snapshot())?.frame ?? .zero
            if !frame.isEmpty && frame.minY < composer.frame.minY && frame.maxY > transcript.frame.minY {
                return true
            }
            Thread.sleep(forTimeInterval: 0.1)
        } while Date() < deadline
        return false
    }
}
