import XCTest

/// `$` in the composer of the demo fleet's sessions (`fake_daemon --demo`), on each of its
/// machines: the owner's `devbox` and `studio`, and `laptop`, where they are a member. Each
/// opens the skill picker of its machine's library.
final class DemoSkillMentionUITests: XCTestCase {
    @MainActor
    func testDollarOpensThePickerOnEveryMachine() throws {
        let app = XCUIApplication()
        try app.launchOnFakeFleet()
        var failures: [String] = []
        for title in ["Rate-limit the public API per key", "Pin the Terraform providers", "Tidy the README badges"] {
            app.tabBars.buttons["Sessions"].tap()
            let row = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", title)).firstMatch
            XCTAssertTrue(row.waitForExistence(timeout: 30), "\(title) is not on the Board")
            row.tap()
            let composer = app.descendants(matching: .any)["composer"].firstMatch
            XCTAssertTrue(composer.waitForExistence(timeout: 10))
            composer.tap()
            composer.typeText("$")
            let picker = app.descendants(matching: .any)["skill-picker"].firstMatch
            let empty = app.descendants(matching: .any)["skill-picker-empty"].firstMatch
            let shown = picker.waitForExistence(timeout: 5) || empty.exists
            shoot("ios-\(title)")
            if !shown { failures.append(title) }
            composer.typeText(XCUIKeyboardKey.delete.rawValue)
            app.navigationBars.buttons.element(boundBy: 0).tap()
        }
        XCTAssertEqual(failures, [], "typing $ showed neither the picker nor its empty note")
    }

    @MainActor
    private func shoot(_ name: String) {
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
