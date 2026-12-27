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
        sleep(3)
        transcript.swipeDown(velocity: .fast)
        let pill = app.buttons["transcript-new"]
        if pill.waitForExistence(timeout: 5) { pill.tap() }
        _ = app.buttons["Interrupt"].firstMatch.waitForNonExistence(timeout: 60)
        for cycle in 1...4 {
            send("delivered \(cycle)")
            for _ in 0..<3 { transcript.swipeDown(velocity: .fast) }
            send("after scrolling up \(cycle)")
            transcript.swipeDown(velocity: .fast)
            transcript.swipeUp(velocity: .fast)
            XCUIDevice.shared.press(.home)
            sleep(2)
            app.activate()
            XCTAssertTrue(composer.waitForExistence(timeout: 20), "gone after the background")
        }
    }
}
