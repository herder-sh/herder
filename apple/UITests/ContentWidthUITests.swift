import XCTest

/// Nothing is wider than the screen (docs/apple-design.md §1): the demo's main screens, pages,
/// a sheet and a session at the largest text size short of the accessibility sizes, where a row of
/// buttons or a line that cannot wrap is widest. A screen fails when any text, button or field
/// on it runs past the window's left or right edge; each screen is attached as a screenshot.
final class ContentWidthUITests: XCTestCase {
    @MainActor
    func testTheDemoFitsTheScreenAtALargeTextSize() throws {
        let app = XCUIApplication()
        app.launchEnvironment["HERDER_PROFILE"] = "width-\(UUID().uuidString)"
        app.launchArguments += ["-UIPreferredContentSizeCategoryName", "UICTContentSizeCategoryXXXL"]
        app.launch()
        let screens = Screens(app: app, test: self)

        let explore = app.buttons["explore-demo"].firstMatch
        XCTAssertTrue(explore.waitForExistence(timeout: 15), "the empty state offers no demo")
        screens.check("welcome")
        explore.tap()
        XCTAssertTrue(app.buttons["leave-demo"].waitForExistence(timeout: 10), "the demo did not open")

        for tab in ["Sessions", "Projects", "Chats", "Hub"] {
            app.tabBars.buttons[tab].tap()
            screens.check(tab.lowercased())
        }

        // Hub's other sections, each checked.
        app.tabBars.buttons["Hub"].tap()
        for section in ["Devices", "Machines", "Providers"] {
            hubSection(section, in: app)
            screens.check(section.lowercased())
        }

        // Hub's pages, and the sheet a person's row opens, each checked from its section, then
        // back to Hub.
        let rows = [
            ("machine", "Machines", "identifier BEGINSWITH 'machines.' AND NOT (identifier BEGINSWITH 'machines.paired.')"),
            ("hub", "Overview", "identifier BEGINSWITH 'machines.paired.'"),
            ("person", "Overview", "identifier BEGINSWITH 'person-'"),
            ("skills", "Overview", "identifier == 'skills-link'"),
        ]
        for (name, section, predicate) in rows {
            app.tabBars.buttons["Hub"].tap()
            hubSection(section, in: app)
            let row = app.buttons.matching(NSPredicate(format: predicate)).firstMatch
            guard screens.reveal(row) else {
                XCTFail("Hub's \(section) has no row for the \(name) page")
                continue
            }
            row.tap()
            screens.check(name)
            screens.back()
        }

        // Last, a session, the task waiting on you: it is pushed full screen, with no tab bar
        // and no navigation bar to come back by.
        app.tabBars.buttons["Sessions"].tap()
        let task = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Waiting for you, '")).firstMatch
        XCTAssertTrue(task.waitForExistence(timeout: 10), "the demo Board has no task waiting on you")
        task.tap()
        screens.check("session")
    }
}

/// Shows `section` of the Hub tab, from its tabs.
@MainActor
private func hubSection(_ section: String, in app: XCUIApplication) {
    let tab = app.segmentedControls["hub-area-tabs"].buttons[section]
    XCTAssertTrue(tab.waitForExistence(timeout: 10), "Hub has no \(section) tab")
    tab.tap()
}

/// Checks and draws each screen of `ContentWidthUITests`.
@MainActor
private struct Screens {
    let app: XCUIApplication
    let test: XCTestCase

    private static let checked: Set<XCUIElement.ElementType> = [
        .staticText, .button, .textField, .secureTextField, .textView, .switch, .link, .image, .menuButton,
    ]

    /// Fails for each element on screen that runs past the window's left or right edge, and
    /// attaches the screen as `width-<screen>`.
    func check(_ screen: String, file: StaticString = #filePath, line: UInt = #line) {
        // Let a push or a sheet finish moving in.
        sleep(1)
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = "width-\(screen)"
        shot.lifetime = .keepAlways
        test.add(shot)

        guard let root = try? app.snapshot() else {
            XCTFail("no snapshot of \(screen)", file: file, line: line)
            return
        }
        let window = app.windows.firstMatch.frame
        var wide: [String] = []
        visit(root) { element in
            guard Self.checked.contains(element.elementType) else { return }
            let frame = element.frame
            // Off screen altogether: a page pushed away, a row scrolled out of a list.
            guard frame.intersects(window), frame.width > 0 else { return }
            if frame.minX < window.minX - 1 || frame.maxX > window.maxX + 1 {
                let name = element.label.isEmpty ? element.identifier : element.label
                wide.append("\(element.elementType.rawValue) “\(name.prefix(60))” at x \(Int(frame.minX))…\(Int(frame.maxX))")
            }
        }
        if !wide.isEmpty {
            XCTFail("\(screen) is wider than the \(Int(window.width)) pt screen:\n" + wide.joined(separator: "\n"),
                    file: file, line: line)
        }
    }

    /// Every element from `element` down, but not inside a sideways scroll (`SidewaysScroll`),
    /// whose table or code is meant to run past the edge, nor the system's own.
    private func visit(_ element: any XCUIElementSnapshot, _ body: (any XCUIElementSnapshot) -> Void) {
        // The system's dimming behind the tab bar spans past the screen on its own.
        guard element.identifier != "sideways", element.identifier != "AdditionalDimmingOverlay" else { return }
        body(element)
        for child in element.children { visit(child, body) }
    }

    /// Scrolls down until `element` can be tapped.
    func reveal(_ element: XCUIElement) -> Bool {
        guard element.waitForExistence(timeout: 5) else { return false }
        for _ in 0..<8 where !element.isHittable { app.swipeUp() }
        return element.isHittable
    }

    /// Back from a pushed page, or closes the sheet a row opened instead.
    func back() {
        let back = app.navigationBars.buttons["BackButton"].firstMatch
        if back.exists, back.isHittable {
            back.tap()
            sleep(1)
        } else {
            dismissSheet()
        }
    }

    func dismissSheet() {
        let close = app.buttons.matching(NSPredicate(format: "label IN {'Close', 'Done'}")).firstMatch
        if close.exists, close.isHittable {
            close.tap()
        } else {
            app.swipeDown(velocity: .fast)
        }
        sleep(1)
    }
}
