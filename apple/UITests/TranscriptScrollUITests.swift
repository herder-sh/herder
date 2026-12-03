import XCTest

/// A long session opens at its end and follows a turn that streams; scrolled up, by a little
/// or to the top, what comes keeps the reader's place, with a round arrow that takes them back
/// to the end. On the owner's iPhone, a session that streamed took them back to its end after
/// their first 50 points up. Against `fake_daemon --long`, whose link and passkey a profile of
/// its own joins: pass them to `xcodebuild test` as `TEST_RUNNER_HERDER_LONG_LINK` and
/// `TEST_RUNNER_HERDER_LONG_PASSKEY`. Skipped without them.
final class TranscriptScrollUITests: XCTestCase {
    @MainActor
    func testALongSessionOpensAtItsEndAndKeepsTheReadersPlace() throws {
        let environment = ProcessInfo.processInfo.environment
        guard let link = environment["HERDER_LONG_LINK"], let passkey = environment["HERDER_LONG_PASSKEY"],
              !link.isEmpty, !passkey.isEmpty else {
            throw XCTSkip("needs HERDER_LONG_LINK and HERDER_LONG_PASSKEY")
        }
        let app = XCUIApplication()
        app.launchEnvironment["HERDER_PROFILE"] = "transcript-scroll-\(UUID().uuidString)"
        app.launchEnvironment["HERDER_FAKE_FLEET"] = link
        app.launchEnvironment["HERDER_FAKE_PASSKEY"] = passkey
        app.launch()
        XCTAssertTrue(app.tabBars.buttons["Board"].waitForExistence(timeout: 30))

        let session = app.buttons.matching(NSPredicate(format: "label CONTAINS 'A long transcript,'")).firstMatch
        XCTAssertTrue(session.waitForExistence(timeout: 30))
        session.tap()
        let transcript = app.descendants(matching: .any)["transcript"].firstMatch
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        let pill = app.buttons["transcript-new"]
        let rounds = app.textViews.matching(NSPredicate(format: "value BEGINSWITH 'Round '"))
        XCTAssertTrue(rounds.firstMatch.waitForExistence(timeout: 10))

        // A turn of 900 rounds, 200 ms apart, three minutes: at the end, following each as it comes.
        composer.tap()
        composer.typeText("Stream rounds.")
        app.buttons["Send"].tap()
        // The keyboard away, as a thumb puts it: down through it from the transcript's foot.
        // With it up, the transcript is a strip too narrow to tell its end by. The drag can
        // leave the end; the arrow takes the reader back.
        // A loaded simulator can let a drag go by, or take seconds to put the keyboard away:
        // up to three drags, each given ten seconds.
        for _ in 0..<3 where app.keyboards.firstMatch.exists {
            transcript.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.92))
                .press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.98)))
            _ = app.keyboards.firstMatch.waitForNonExistence(timeout: 10)
        }
        XCTAssertFalse(app.keyboards.firstMatch.exists, "the keyboard did not go")
        if pill.waitForExistence(timeout: 1) { pill.tap() }
        for _ in 0..<2 {
            sleep(1)
            let inView = Self.aRoundInView(transcript)
            XCTAssertTrue(inView, "the end of the transcript is out of view")
            XCTAssertFalse(pill.exists, "the transcript left its end as rounds came")
        }

        // A little up, where the end took the owner back, then to the top: the rounds that
        // come leave the reader where they were.
        let scrolls: [(String, () -> Void)] = [
            ("a little up", {
                let start = transcript.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.4))
                start.press(forDuration: 0.05, thenDragTo: start.withOffset(CGVector(dx: 0, dy: 80)),
                            withVelocity: .slow, thenHoldForDuration: 0.3)
            }),
            ("at the top", { for _ in 0..<6 { transcript.swipeDown(velocity: .fast) } }),
        ]
        for (shape, scroll) in scrolls {
            scroll()
            sleep(1)
            guard let (text, frame) = Self.textInView(transcript) else {
                XCTFail("\(shape): nothing to read after scrolling up")
                continue
            }
            XCTAssertTrue(pill.waitForExistence(timeout: 5), "\(shape): no arrow to the end while scrolled up")
            sleep(2)
            // From a snapshot, as the text was found: asked for by its value, a row that had left
            // the view failed the query itself ("Failed to get matching snapshot"), not the check.
            let now = Self.frame(of: text, in: transcript)
            XCTAssertNotNil(now, "\(shape): what the reader read left the view")
            if let now {
                XCTAssertEqual(now.minY, frame.minY, accuracy: 1, "\(shape): the transcript moved under the reader")
            }
        }

        // The pill goes back to the end, which follows again.
        pill.tap()
        XCTAssertTrue(pill.waitForNonExistence(timeout: 5))
        sleep(1)
        XCTAssertTrue(Self.aRoundInView(transcript), "the arrow did not take the reader to the end")
        XCTAssertFalse(pill.exists, "the transcript left its end again")
    }

    /// Whether a round shows in `transcript`, within ten seconds: from one snapshot of it at a
    /// time. A round comes every 200 ms and takes the one before up out of view; the rounds
    /// asked for one by one, near a second apiece on the simulator, were each answered for
    /// another moment, and those in view had left it by the time they were asked.
    @MainActor
    private static func aRoundInView(_ transcript: XCUIElement) -> Bool {
        let deadline = Date().addingTimeInterval(10)
        repeat {
            if let snapshot = try? transcript.snapshot() {
                let view = snapshot.frame
                if rounds(in: snapshot).contains(where: { $0.frame.maxY > view.minY && $0.frame.minY < view.maxY }) {
                    return true
                }
            }
            Thread.sleep(forTimeInterval: 0.1)
        } while Date() < deadline
        return false
    }

    /// The text of a block in view in `transcript`, a round's if one shows, and where it is:
    /// from one snapshot of it. Asked block by block whether it was hittable, near a second
    /// apiece on a loaded simulator, the rounds took longer than the turn streams: it ended and
    /// folded them away, and there was nothing left to read.
    @MainActor
    private static func textInView(_ transcript: XCUIElement) -> (String, CGRect)? {
        guard let snapshot = try? transcript.snapshot() else { return nil }
        let view = snapshot.frame
        let shown = texts(in: snapshot).filter { $0.frame.maxY > view.minY && $0.frame.minY < view.maxY }
            .compactMap { block in (block.value as? String).map { ($0, block.frame) } }
            .filter { !$0.0.isEmpty }
        return shown.first { $0.0.hasPrefix("Round ") } ?? shown.first
    }

    /// Where the block reading `text` is in `transcript`, from one snapshot of it; `nil` if it
    /// is not in view.
    @MainActor
    private static func frame(of text: String, in transcript: XCUIElement) -> CGRect? {
        guard let snapshot = try? transcript.snapshot() else { return nil }
        let view = snapshot.frame
        return texts(in: snapshot).first { $0.value as? String == text }
            .map(\.frame)
            .flatMap { $0.maxY > view.minY && $0.minY < view.maxY ? $0 : nil }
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
}
