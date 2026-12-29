import XCTest

/// Drafts of new sessions on iPhone, on the fake daemons of `FakeFleetUITests`: several chats
/// written and closed each keep a row that opens its own text, also once the app has restarted.
final class DraftsUITests: XCTestCase {
    private let first = "Why is the sky blue?"
    private let second = "What is a good name?"

    @MainActor
    func testSeveralDraftsAreKeptOverARestartAndDroppedOneByOne() throws {
        let app = XCUIApplication()
        try app.launchOnFakeFleet()
        app.select(tab: "Chats")
        for text in [first, second] { write(text, in: app) }
        // One nothing was written in leaves no row.
        write(nil, in: app)
        XCTAssertTrue(row(first, in: app).waitForExistence(timeout: 5), "the first draft has no row")
        XCTAssertTrue(row(second, in: app).exists, "the second draft has no row")
        XCTAssertFalse(app.buttons["New session draft"].exists, "an empty draft left a row")
        attach("ios-drafts-chats", app)
        // A chat's draft is not among the sessions.
        app.select(tab: "Sessions")
        XCTAssertTrue(app.navigationBars.buttons["New session"].waitForExistence(timeout: 5))
        XCTAssertFalse(row(first, in: app).exists, "a chat's draft shows in Sessions")

        app.terminate()
        try app.launchOnFakeFleet()
        app.select(tab: "Chats")
        for text in [first, second] {
            XCTAssertTrue(row(text, in: app).waitForExistence(timeout: 10), "\(text) is gone after a restart")
            row(text, in: app).tap()
            let composer = app.descendants(matching: .any)["composer"].firstMatch
            XCTAssertTrue(composer.waitForExistence(timeout: 10))
            XCTAssertEqual(composer.value as? String, text)
            close(app)
        }

        drop(first, in: app)
        XCTAssertTrue(row(second, in: app).exists, "dropping one draft took the other")
        drop(second, in: app)
    }

    @MainActor
    private func row(_ text: String, in app: XCUIApplication) -> XCUIElement {
        app.buttons["Draft: \(text)"].firstMatch
    }

    @MainActor
    private func write(_ text: String?, in app: XCUIApplication) {
        let new = app.navigationBars["Chats"].buttons["New chat"]
        XCTAssertTrue(new.waitForExistence(timeout: 10))
        new.tap()
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        if let text {
            composer.tap()
            XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 15), "tapping the prompt shows no keyboard")
            composer.typeText(text)
        }
        close(app)
    }

    @MainActor
    private func close(_ app: XCUIApplication) {
        let close = app.buttons["Close"].firstMatch
        XCTAssertTrue(close.waitForExistence(timeout: 5))
        close.tap()
        XCTAssertTrue(close.waitForNonExistence(timeout: 5), "the draft stayed open")
    }

    /// Taps the cross at the end of the draft's row.
    @MainActor
    private func drop(_ text: String, in app: XCUIApplication) {
        let row = row(text, in: app)
        row.coordinate(withNormalizedOffset: CGVector(dx: 1, dy: 0.4)).withOffset(CGVector(dx: -10, dy: 0)).tap()
        XCTAssertTrue(row.waitForNonExistence(timeout: 5), "\(text) was not dropped")
    }

    @MainActor
    private func attach(_ name: String, _ app: XCUIApplication) {
        let attachment = XCTAttachment(screenshot: app.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}
