import XCTest

/// Mentions a skill in a Mac composer with `$`, on the demo fleet, whose machines have the skill
/// library's `release-notes`, `review-pr` and `migrate-db`. Drives the copy of the app at
/// `HERDER_APP`, as `TooltipUITests`; each step attaches a screenshot, which CI exports.
@MainActor
final class SkillMentionUITests: XCTestCase {
    /// A finished demo session on `devbox`.
    private static let idle = "Tidy the README badges"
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

    func testDollarOpensThePickerAndTheChosenSkillIsSent() throws {
        open(Self.idle)
        let composer = app.descendants(matching: .any)["composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 15))
        composer.click()

        composer.typeText("$")
        let option = app.buttons["skill-option-review-pr"]
        let shown = option.waitForExistence(timeout: 10)
        shoot("mac-skill-picker")
        XCTAssertTrue(shown, "typing $ opened no skill picker")

        // Typing narrows it; Return chooses the first and draws it as a chip.
        composer.typeText("rev")
        XCTAssertTrue(option.waitForExistence(timeout: 2))
        XCTAssertFalse(app.buttons["skill-option-migrate-db"].exists, "$rev still offers migrate-db")
        composer.typeKey(.return, modifierFlags: [])
        XCTAssertTrue(option.waitForNonExistence(timeout: 5), "the picker stayed open")
        composer.typeText("the open pull request.")
        shoot("mac-skill-chosen")

        composer.typeKey(.return, modifierFlags: [])
        let sent = app.staticTexts.matching(NSPredicate(format: "label CONTAINS %@", "$review-pr the open pull request.")).firstMatch
        let arrived = sent.waitForExistence(timeout: 15)
        shoot("mac-skill-sent")
        XCTAssertTrue(arrived, "the prompt with $review-pr was not sent")
    }

    // MARK: Helpers

    private func open(_ session: String) {
        let row = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", ", \(session),")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 30), "\(session) is not on the Board")
        let transcript = app.descendants(matching: .any)["transcript"].firstMatch
        let titles = app.staticTexts.matching(NSPredicate(format: "label == %@", session))
        let onBoard = titles.count
        for _ in 0..<3 where titles.count <= onBoard {
            Thread.sleep(forTimeInterval: 1)
            row.click()
            _ = transcript.waitForExistence(timeout: 5)
            for _ in 0..<20 where titles.count <= onBoard { Thread.sleep(forTimeInterval: 0.25) }
        }
        XCTAssertGreaterThan(titles.count, onBoard, "\(session) did not open")
    }

    private func shoot(_ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
