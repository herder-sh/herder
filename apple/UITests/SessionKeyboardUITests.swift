import XCTest

/// On iPhone a session opens on its transcript, not the keyboard, and dragging the transcript
/// puts the keyboard away. Opens the session of `fake-host-1` waiting on an approval, against the
/// fake daemons of `FakeFleetUITests`, pairing first unless an earlier test did.
final class SessionKeyboardUITests: XCTestCase {
    @MainActor
    func testSessionOpensWithoutTheKeyboardAndDraggingTheTranscriptDismissesIt() throws {
        let app = XCUIApplication()
        try app.launchOnFakeFleet()

        app.openWaitingTask()
        // With the approval pinned, the transcript still shows.
        let transcript = app.descendants(matching: .any)["transcript"].firstMatch
        XCTAssertTrue(transcript.waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["Allow"].exists)
        XCTAssertTrue(app.message("Run the tests.").isHittable)
        XCTAssertFalse(app.keyboards.firstMatch.waitForExistence(timeout: 2), "the keyboard opened with the session")

        let composer = app.descendants(matching: .any)["composer"].firstMatch
        composer.tap()
        // The first keyboard of a run can stall a busy simulator for seconds, lose its connection
        // to the system and go again by itself: tap again, as a person would.
        for _ in 0..<2 where !app.keyboards.firstMatch.waitForExistence(timeout: 5) { composer.tap() }
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "tapping the prompt shows no keyboard")
        // The keyboard leaves the pinned approval its Allow and Deny.
        XCTAssertTrue(app.buttons["Allow"].isHittable, "the keyboard squeezed the approval to its header")
        // Down through the keyboard, as a thumb would: it follows the drag and goes. The drag
        // starts at the transcript's foot, just above the pinned card: with the keyboard up the
        // rest of what is left of it can fall under the header.
        transcript.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.92))
            .press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.98)))
        XCTAssertTrue(app.keyboards.firstMatch.waitForNonExistence(timeout: 5), "dragging the transcript keeps the keyboard")
    }
}
