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

    func testLoading() {
        let app = launch("loading")
        XCTAssertTrue(showing("Reaching your iPhone", in: app).waitForExistence(timeout: 30))
        attach("loading")
    }

    func testRefreshing() {
        let app = launch("refreshing")
        XCTAssertTrue(showing("p22-fleet-link", in: app).waitForExistence(timeout: 30))
        XCTAssertTrue(showing("Updating", in: app).waitForExistence(timeout: 10))
        attach("refreshing")
    }

    /// Reply listens at once; Done shows the words, and Send sends them.
    @MainActor
    func testRead() {
        let app = launch("read")
        XCTAssertTrue(showing("The fleet link now names", in: app).waitForExistence(timeout: 30))
        attach("read")
        let reply = app.buttons["Reply"]
        let done = app.buttons["Done"]
        // The read text can appear before the bottom bar is ready to receive a tap.
        XCTAssertTrue(reply.wait(for: \.isHittable, toEqual: true, timeout: 15), "Reply never became tappable")
        reply.tap()
        if !done.waitForExistence(timeout: 10), reply.isHittable {
            reply.tap()
        }
        XCTAssertTrue(done.wait(for: \.isHittable, toEqual: true, timeout: 15), "Reply did not open listening")
        done.tap()
        XCTAssertTrue(showing("Nobody’s on 20", in: app).waitForExistence(timeout: 10), "Done did not show the transcript")
        app.buttons["Send"].tap()
        XCTAssertTrue(showing("You’ll feel a tap", in: app).waitForExistence(timeout: 10), "Send did not show confirmation")
    }

    func testListening() {
        let app = launch("listening")
        XCTAssertTrue(showing("Listening", in: app).waitForExistence(timeout: 30))
        attach("listening")
    }

    func testHeard() {
        let app = launch("heard")
        XCTAssertTrue(showing("Nobody’s on 20", in: app).waitForExistence(timeout: 30))
        attach("heard")
    }

    func testSending() {
        let app = launch("sending")
        XCTAssertTrue(showing("Sending", in: app).waitForExistence(timeout: 30))
        attach("sending")
    }

    func testSendFailed() {
        let app = launch("send-failed")
        XCTAssertTrue(showing("Not sent", in: app).waitForExistence(timeout: 30))
        attach("send-failed")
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
