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

        // A turn of 300 rounds, 200 ms apart, a minute: at the end, following each as it comes.
        composer.tap()
        composer.typeText("Stream rounds.")
        app.buttons["Send"].tap()
        // The keyboard away, as a thumb puts it: down through it from the transcript's foot.
        // With it up, the transcript is a strip too narrow to tell its end by. The drag can
        // leave the end; the arrow takes the reader back.
        if app.keyboards.firstMatch.exists {
            transcript.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.92))
                .press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.98)))
            _ = app.keyboards.firstMatch.waitForNonExistence(timeout: 5)
        }
        if pill.waitForExistence(timeout: 1) { pill.tap() }
        for _ in 0..<2 {
            sleep(1)
            let inView = rounds.allElementsBoundByIndex.contains { $0.isHittable }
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
            let read = rounds.allElementsBoundByIndex.first { $0.isHittable }
                ?? app.textViews.allElementsBoundByIndex.first { $0.isHittable && transcript.frame.contains($0.frame.origin) }
            guard let reading = read else {
                XCTFail("\(shape): nothing to read after scrolling up")
                continue
            }
            let frame = reading.frame
            XCTAssertTrue(pill.waitForExistence(timeout: 5), "\(shape): no arrow to the end while scrolled up")
            sleep(2)
            XCTAssertEqual(reading.frame.minY, frame.minY, accuracy: 1, "\(shape): the transcript moved under the reader")
        }

        // The pill goes back to the end, which follows again.
        pill.tap()
        XCTAssertTrue(pill.waitForNonExistence(timeout: 5))
        sleep(1)
        XCTAssertTrue(rounds.allElementsBoundByIndex.contains { $0.isHittable }, "the arrow did not take the reader to the end")
        XCTAssertFalse(pill.exists, "the transcript left its end again")
    }
}
