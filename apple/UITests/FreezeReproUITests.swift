import XCTest

/// Throwaway, for #1514: a reader's use of a long session on the iPhone, until it freezes.
final class FreezeReproUITests: XCTestCase {
    @MainActor
    func testFreeze() throws {
        continueAfterFailure = false
        let environment = ProcessInfo.processInfo.environment
        let app = XCUIApplication()
        app.launchEnvironment["HERDER_PROFILE"] = "freeze-\(UUID().uuidString)"
        app.launchEnvironment["HERDER_FAKE_FLEET"] = try XCTUnwrap(environment["HERDER_LONG_LINK"])
        app.launchEnvironment["HERDER_FAKE_PASSKEY"] = try XCTUnwrap(environment["HERDER_LONG_PASSKEY"])
        app.launchEnvironment["HERDER_REPRO"] = environment["HERDER_REPRO"] ?? ""
        app.launch()
        let session = app.buttons.matching(NSPredicate(format: "label CONTAINS 'A long transcript,'")).firstMatch
        XCTAssertTrue(session.waitForExistence(timeout: 60), "no session")
        session.tap()
        let transcript = app.descendants(matching: .any)["transcript"].firstMatch
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 20), "no composer")
        func send(_ text: String) {
            composer.tap()
            composer.typeText(text)
            app.buttons["Send"].tap()
        }
        send("Stream rounds.")
        sleep(2)
        let pill = app.buttons["transcript-new"]
        // As in the test that froze: up while the turn streams, and back to its end by the arrow.
        for cycle in 1...8 {
            for _ in 0..<2 { transcript.swipeDown(velocity: .fast) }
            // The turn ended and folded what was read: nothing more to repeat.
            if !pill.waitForExistence(timeout: 20), !app.buttons["Interrupt"].firstMatch.exists { break }
            // The turn can end, and fold, between the wait and the tap: tapped by its place then.
            let at = pill.exists ? pill.frame : .zero
            guard !at.isEmpty else { break }
            app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: at.midX, dy: at.midY)).tap()
            XCTAssertTrue(pill.waitForNonExistence(timeout: 20), "the arrow stayed, cycle \(cycle)")
            sleep(1)
        }
    }

    /// The prompt box growing a line at a time: the app tells how far short of its end it is.
    @MainActor
    func testEnd() throws {
        let environment = ProcessInfo.processInfo.environment
        let app = XCUIApplication()
        app.launchEnvironment["HERDER_PROFILE"] = "end-\(UUID().uuidString)"
        app.launchEnvironment["HERDER_FAKE_FLEET"] = try XCTUnwrap(environment["HERDER_LONG_LINK"])
        app.launchEnvironment["HERDER_FAKE_PASSKEY"] = try XCTUnwrap(environment["HERDER_LONG_PASSKEY"])
        app.launch()
        let session = app.buttons.matching(NSPredicate(format: "label CONTAINS 'A long transcript,'")).firstMatch
        XCTAssertTrue(session.waitForExistence(timeout: 60), "no session")
        session.tap()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 20), "no composer")
        composer.tap()
        for _ in 0..<6 {
            composer.typeText("one more line of text for the box to grow ")
            sleep(1)
        }
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.lifetime = .keepAlways
        add(shot)
    }
}
