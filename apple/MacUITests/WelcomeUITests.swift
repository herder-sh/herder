import AppKit
import XCTest

/// Welcome on a fresh Mac, in the real app: "I already use herder" opens Add a machine over it,
/// laid out and with its link field, and copying a `herder://fleet` link there opens Join in its
/// place; "Get started" goes on to the name. 0.28.0's Add a machine dimmed the window and showed
/// nothing. Drives the copy of the app at `HERDER_APP` on a profile of its own with no machines;
/// `HERDER_PAIR_LINK` is the demo fleet's link, copied as another device would share it.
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

    func testIAlreadyUseHerderOpensAddAMachine() throws {
        let sheet = try openAddMachine()
        expectLaidOut(sheet)
        attachScreenshot("mac-welcome-add-machine")
    }

    func testGetStartedAsksForTheName() throws {
        press("welcome-new")
        XCTAssertTrue(element("welcome-name").waitForExistence(timeout: 10), "Get started did not ask for the name")
        XCTAssertFalse(app.sheets.firstMatch.exists, "Get started opened a sheet")
    }

    /// The owner's next step: on Add a machine, copying another device's `herder://fleet` link
    /// opens Join in its place, as the Mac watches the clipboard there.
    func testACopiedFleetLinkOpensJoin() throws {
        let link = try XCTUnwrap(ProcessInfo.processInfo.environment["HERDER_PAIR_LINK"], "needs HERDER_PAIR_LINK")
        let sheet = try openAddMachine()
        let pasteboard = NSPasteboard.general
        let kept = pasteboard.string(forType: .string)
        defer {
            pasteboard.clearContents()
            if let kept { pasteboard.setString(kept, forType: .string) }
        }
        pasteboard.clearContents()
        pasteboard.setString(link, forType: .string)
        let join = sheet.staticTexts.matching(NSPredicate(format: "label BEGINSWITH 'Sign in to your'")).firstMatch
        XCTAssertTrue(join.waitForExistence(timeout: 10), "the copied link did not open Join")
        XCTAssertFalse(sheet.descendants(matching: .any)["pairing-link"].exists, "Add a machine still shows")
        expectLaidOut(app.sheets.firstMatch)
        attachScreenshot("mac-welcome-join")
    }

    // MARK: Helpers

    /// Presses "I already use herder" on Welcome; Add a machine's sheet, once it shows its link
    /// field.
    private func openAddMachine() throws -> XCUIElement {
        press("welcome-existing")
        let sheet = app.sheets.firstMatch
        XCTAssertTrue(sheet.waitForExistence(timeout: 10), "no sheet came up")
        XCTAssertTrue(sheet.descendants(matching: .any)["pairing-link"].waitForExistence(timeout: 10),
                      "the sheet shows no link field")
        return sheet
    }

    private func press(_ identifier: String) {
        let button = element(identifier)
        XCTAssertTrue(button.waitForExistence(timeout: 30), "no \(identifier): Welcome did not show")
        button.click()
    }

    private func element(_ identifier: String) -> XCUIElement {
        app.descendants(matching: .any)[identifier].firstMatch
    }

    /// The sheet has a size, within the window, and a Close button.
    private func expectLaidOut(_ sheet: XCUIElement) {
        let size = sheet.frame.size
        XCTAssertTrue(size.width >= 400 && size.height >= 240, "the sheet is \(size)")
        let window = app.windows.firstMatch.frame
        XCTAssertLessThanOrEqual(size.height, window.height + 1, "the sheet is \(size), taller than the window \(window.size)")
        XCTAssertTrue(sheet.buttons["Close"].exists, "the sheet shows no Close button")
    }

    private func attachScreenshot(_ name: String) {
        let screenshot = XCTAttachment(screenshot: app.screenshot())
        screenshot.name = name
        screenshot.lifetime = .keepAlways
        add(screenshot)
    }
}
