import AppKit
import XCTest

/// Welcome on a fresh Mac, in the real app: it asks what the Mac is for; Run agents here shows
/// the install for Terminal, and Use my machines from here today's choices. "Use a QR code or
/// link instead" asks for your other
/// device's link in Welcome itself, and pasting a `herder://fleet` link there, or opening one,
/// signs in to its machines in Welcome too, with no sheet over it; "Get started" goes on to the
/// name. A sheet over Welcome came up dimmed and empty on a real Mac. Drives the copy of the app
/// at `HERDER_APP` on a profile of its own with no machines; `HERDER_PAIR_LINK` is the demo
/// fleet's link, copied as another device would share it.
///
/// Here rather than in HerderKit's tests: SwiftUI builds a window's accessibility tree only
/// for an assistive client such as XCUITest, so a `swift test` process found no Welcome
/// buttons to press.
@MainActor
final class WelcomeUITests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() async throws {
        continueAfterFailure = false
        let environment = ProcessInfo.processInfo.environment
        let path = try XCTUnwrap(environment["HERDER_APP"], "needs HERDER_APP")
        app = XCUIApplication(url: URL(fileURLWithPath: path))
        // No fake fleet: a profile with no machines shows Welcome.
        app.launchEnvironment["HERDER_PROFILE"] = "ui-tests-\(UUID().uuidString)"
        app.launch()
    }

    override func tearDown() async throws {
        app?.terminate()
    }

    func testRunAgentsHereShowsTheInstallForTerminal() throws {
        XCTAssertTrue(element("welcome-use-machines").waitForExistence(timeout: 30), "Welcome did not ask what the Mac is for")
        attachScreenshot("mac-welcome-purpose")
        press("welcome-run-here")
        XCTAssertTrue(element("welcome-paste").waitForExistence(timeout: 10), "Run agents here asks for no link")
        XCTAssertTrue(element("run-here-waiting").waitForExistence(timeout: 10), "Run agents here does not wait for herder")
        XCTAssertFalse(app.sheets.firstMatch.exists, "a sheet came up over Welcome")
        attachScreenshot("mac-welcome-run-here")
        press("welcome-back")
        XCTAssertTrue(element("welcome-run-here").waitForExistence(timeout: 10), "Back did not ask again")
    }

    func testAQRCodeOrLinkAsksForItInWelcome() throws {
        press("welcome-use-machines")
        press("welcome-code")
        XCTAssertTrue(element("welcome-paste").waitForExistence(timeout: 10), "Welcome asks for no link")
        XCTAssertFalse(app.sheets.firstMatch.exists, "a sheet came up over Welcome")
        attachScreenshot("mac-welcome-code")
    }

    func testGetStartedAsksForTheName() throws {
        press("welcome-use-machines")
        press("welcome-new")
        XCTAssertTrue(element("welcome-name").waitForExistence(timeout: 10), "Get started did not ask for the name")
        XCTAssertFalse(app.sheets.firstMatch.exists, "Get started opened a sheet")
    }

    /// The owner's next step: pasting another device's `herder://fleet` link signs in to its
    /// machines right in Welcome.
    func testAPastedFleetLinkSignsInInWelcome() throws {
        let link = try XCTUnwrap(ProcessInfo.processInfo.environment["HERDER_PAIR_LINK"], "needs HERDER_PAIR_LINK")
        let pasteboard = NSPasteboard.general
        let kept = pasteboard.string(forType: .string)
        defer {
            pasteboard.clearContents()
            if let kept { pasteboard.setString(kept, forType: .string) }
        }
        pasteboard.clearContents()
        pasteboard.setString(link, forType: .string)
        press("welcome-use-machines")
        press("welcome-code")
        press("welcome-paste")
        expectSigningInInWelcome()
        attachScreenshot("mac-welcome-join")
    }

    /// The nearby path hands Welcome a `herder://fleet` link as opening one does: signing in
    /// shows in Welcome, with nothing over it. In 0.28.2 a sheet came up instead, and on a real
    /// Mac it showed dimmed and empty.
    func testAFleetLinkSignsInInWelcome() throws {
        let link = try XCTUnwrap(ProcessInfo.processInfo.environment["HERDER_PAIR_LINK"], "needs HERDER_PAIR_LINK")
        XCTAssertTrue(element("welcome-run-here").waitForExistence(timeout: 30), "Welcome did not show")
        app.open(try XCTUnwrap(URL(string: link)))
        expectSigningInInWelcome()
        attachScreenshot("mac-welcome-join-link")
    }

    // MARK: Helpers

    /// Welcome shows signing in, its title and its button, within the window and with no sheet.
    private func expectSigningInInWelcome() {
        let button = element("join-fleet")
        XCTAssertTrue(button.waitForExistence(timeout: 10), "Welcome shows no Sign in button")
        // On the Mac a text's words are its value, not its label.
        let title = NSPredicate(format: "label BEGINSWITH %@ OR value BEGINSWITH %@", "Sign in to your", "Sign in to your")
        XCTAssertTrue(app.staticTexts.matching(title).firstMatch.waitForExistence(timeout: 5), "Welcome shows no sign-in title")
        XCTAssertFalse(app.sheets.firstMatch.exists, "a sheet came up over Welcome")
        let window = app.windows.firstMatch.frame
        XCTAssertTrue(window.insetBy(dx: -1, dy: -1).contains(button.frame), "the Sign in button \(button.frame) is cut off")
    }

    private func press(_ identifier: String) {
        let button = element(identifier)
        XCTAssertTrue(button.waitForExistence(timeout: 30), "no \(identifier): Welcome did not show")
        button.click()
    }

    private func element(_ identifier: String) -> XCUIElement {
        app.descendants(matching: .any)[identifier].firstMatch
    }

    private func attachScreenshot(_ name: String) {
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = name
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }
}
