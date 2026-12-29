import XCTest

/// Throwaway, for #1514: flings up a long, idle session on the iPhone. The app's log says how far.
final class FlickReproUITests: XCTestCase {
    @MainActor
    func testFlick() throws {
        continueAfterFailure = false
        let environment = ProcessInfo.processInfo.environment
        let app = XCUIApplication()
        app.launchEnvironment["HERDER_PROFILE"] = "flick-\(UUID().uuidString)"
        app.launchEnvironment["HERDER_FAKE_FLEET"] = try XCTUnwrap(environment["HERDER_LONG_LINK"])
        app.launchEnvironment["HERDER_FAKE_PASSKEY"] = try XCTUnwrap(environment["HERDER_LONG_PASSKEY"])
        app.launchEnvironment["HERDER_REPRO"] = environment["HERDER_REPRO"] ?? "off"
        app.launch()
        let session = app.buttons.matching(NSPredicate(format: "label CONTAINS 'A long transcript,'")).firstMatch
        XCTAssertTrue(session.waitForExistence(timeout: 60), "no session")
        session.tap()
        let transcript = app.descendants(matching: .any)["transcript"].firstMatch
        XCTAssertTrue(transcript.waitForExistence(timeout: 20), "no transcript")
        sleep(3)
        let speed = XCUIGestureVelocity(rawValue: CGFloat(Double(environment["HERDER_SPEED"] ?? "") ?? 8000))
        for _ in 0..<8 { transcript.swipeDown(velocity: speed) }
        sleep(4)
    }
}
