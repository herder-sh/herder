import XCTest

/// The watch app's screens on demo sessions, to compare with the design: attached as
/// `watch-<screen>.png`, which the `apple` workflow's watch job uploads.
final class WatchScreenshotTests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    private func launch(_ screen: String) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-demo", "-screen", screen]
        app.launch()
        return app
    }

    /// Whatever shows `text`: a row's texts make up its button's label.
    private func showing(_ text: String, in app: XCUIApplication) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
    }

    private func attach(_ name: String) {
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = "watch-\(name)"
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    func testSessions() {
        let app = launch("sessions")
        XCTAssertTrue(showing("p22-fleet-link", in: app).waitForExistence(timeout: 30))
        attach("sessions")
        // The Crown scrolls the rest.
        app.swipeUp()
        attach("sessions-scrolled")
    }

    func testRead() {
        let app = launch("read")
        XCTAssertTrue(showing("The fleet link now names", in: app).waitForExistence(timeout: 30))
        attach("read")
        // Reply opens the watch's own text input, addressed to the session.
        app.buttons.matching(NSPredicate(format: "label CONTAINS %@", "Reply")).firstMatch.tap()
        sleep(3)
        attach("speak")
    }

    func testSent() {
        let app = launch("sent")
        XCTAssertTrue(showing("You’ll feel a tap", in: app).waitForExistence(timeout: 30))
        attach("sent")
    }

    func testWidget() {
        let app = launch("widget")
        XCTAssertTrue(showing("need you", in: app).waitForExistence(timeout: 30))
        attach("widget")
    }

    func testUnavailable() {
        let app = launch("unavailable")
        XCTAssertTrue(showing("Open herder on your iPhone", in: app).waitForExistence(timeout: 30))
        attach("unavailable")
    }
}
