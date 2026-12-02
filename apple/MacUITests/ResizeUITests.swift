import XCTest

/// Resizing the window across the width where the list pane moves beside the open session
/// (`ListAndSession`, 820 points), by every way the owner does: dragging its edge, zooming it
/// (a double click on its title bar) and full screen. The owner's app crashed each time it
/// went full screen: SwiftUI took down the pane's list in the middle of the window's live
/// resize, and asserted as the list laid out its rows once more. Drives the copy of the app at
/// `HERDER_APP` on the demo fleet, as `TooltipUITests`.
@MainActor
final class ResizeUITests: XCTestCase {
    /// A finished demo session.
    private static let session = "Tidy the README badges"
    /// Narrow enough that the open session takes the list's place, with the sidebar's rail.
    private static let narrow: CGFloat = 700
    private var app: XCUIApplication!

    override func setUp() async throws {
        continueAfterFailure = false
        let environment = ProcessInfo.processInfo.environment
        let path = try XCTUnwrap(environment["HERDER_APP"], "needs HERDER_APP")
        app = XCUIApplication(url: URL(fileURLWithPath: path))
        app.launchEnvironment["HERDER_PROFILE"] = "ui-tests-\(UUID().uuidString)"
        app.launchEnvironment["HERDER_FAKE_FLEET"] = try XCTUnwrap(environment["HERDER_PAIR_LINK"], "needs HERDER_PAIR_LINK")
        app.launchEnvironment["HERDER_FAKE_PASSKEY"] = try XCTUnwrap(environment["HERDER_PASSKEY"], "needs HERDER_PASSKEY")
        app.launch()
    }

    override func tearDown() async throws {
        app?.terminate()
    }

    func testResizingTheBoardKeepsTheAppRunning() {
        let row = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", ", \(Self.session),")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 30), "\(Self.session) is not on the Board")
        resizeAcross()
    }

    func testResizingAnOpenSessionKeepsTheAppRunning() {
        zoom()
        open(Self.session)
        resizeAcross()
    }

    // MARK: Helpers

    /// Takes the window across 820 points of content and back a few times each way.
    private func resizeAcross() {
        for round in 1...3 {
            resize(toWidth: Self.narrow)
            alive("narrowing the window, round \(round)")
            zoom()
            alive("zooming the window, round \(round)", wide: true)
            zoom()
            alive("zooming the window back, round \(round)")
            fullScreen(true)
            alive("entering full screen, round \(round)", wide: true)
            fullScreen(false)
            alive("leaving full screen, round \(round)")
        }
    }

    /// Checks the app still runs after `step`, which left the window `wide`: wide enough that
    /// the list shows beside the session, and so took it across.
    private func alive(_ step: String, wide: Bool = false) {
        Thread.sleep(forTimeInterval: 1)
        XCTAssertEqual(app.state, .runningForeground, "the app quit \(step)")
        let window = app.windows.firstMatch
        XCTAssertTrue(window.waitForExistence(timeout: 10), "no window after \(step)")
        let width = window.frame.width
        XCTContext.runActivity(named: "\(step): the window is \(Int(width)) wide") { _ in }
        if wide { XCTAssertGreaterThan(width, 1000, "\(step) left the window too narrow to cross") }
    }

    /// Drags the window's right edge to make it `width` wide.
    private func resize(toWidth width: CGFloat) {
        let window = app.windows.firstMatch
        XCTAssertTrue(window.waitForExistence(timeout: 30))
        // Where AppKit takes the edge for a resize differs by a few points between releases.
        for inset in [-2, 0, 3] as [CGFloat] where abs(window.frame.width - width) > 40 {
            let edge = window.coordinate(withNormalizedOffset: CGVector(dx: 1, dy: 0.5)).withOffset(CGVector(dx: inset, dy: 0))
            edge.press(forDuration: 0.3, thenDragTo: edge.withOffset(CGVector(dx: width - window.frame.width, dy: 0)))
            Thread.sleep(forTimeInterval: 1)
        }
        XCTAssertLessThan(window.frame.width, 900, "dragging its edge did not narrow the window")
    }

    /// Window > Zoom, as a double click on the title bar.
    private func zoom() {
        let window = app.windows.firstMatch
        XCTAssertTrue(window.waitForExistence(timeout: 30))
        app.menuBars.menuBarItems["Window"].click()
        let zoom = app.menuBars.menuItems["Zoom"]
        XCTAssertTrue(zoom.waitForExistence(timeout: 5), "no Window > Zoom")
        zoom.click()
        Thread.sleep(forTimeInterval: 2)
    }

    /// View or Window > Enter (or Exit) Full Screen, as the window's green button; then waits
    /// out the animation. ⌃⌘F, typed, left CI's window as it was.
    private func fullScreen(_ enter: Bool) {
        let title = enter ? "Enter Full Screen" : "Exit Full Screen"
        var done = false
        for menu in ["View", "Window"] where !done {
            app.menuBars.menuBarItems[menu].click()
            let item = app.menuBars.menuItems[title]
            if item.waitForExistence(timeout: 2) {
                item.click()
                done = true
            } else {
                app.typeKey(.escape, modifierFlags: [])
            }
        }
        let button = app.windows.firstMatch.buttons[XCUIIdentifierFullScreenWindow]
        if !done, enter, button.exists {
            button.click()
            done = true
        }
        XCTAssertTrue(done, "no \(title)")
        Thread.sleep(forTimeInterval: 3)
    }

    private func open(_ session: String) {
        let row = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", ", \(session),")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 30), "\(session) is not on the Board")
        let titles = app.staticTexts.matching(NSPredicate(format: "label == %@", session))
        let onBoard = titles.count
        // The Board reorders its rows as the machines report in: click once the row stays put.
        for _ in 0..<3 where titles.count <= onBoard {
            settle(row)
            row.click()
            for _ in 0..<20 where titles.count <= onBoard { Thread.sleep(forTimeInterval: 0.25) }
        }
        XCTAssertGreaterThan(titles.count, onBoard, "\(session) did not open")
    }

    private func settle(_ element: XCUIElement) {
        var last = element.frame
        for _ in 0..<10 {
            Thread.sleep(forTimeInterval: 0.5)
            if element.frame == last { return }
            last = element.frame
        }
    }
}
