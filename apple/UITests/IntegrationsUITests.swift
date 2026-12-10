import XCTest

/// Integrations is a tab of its own, here inside the demo, whose devbox runs the Slack bots
/// `trash-can` and `acme-ops`: opens the catalog, `trash-can`'s page from its installed row, and
/// Add Bot from Slack's Install, attaching each as a screenshot (`ios-integrations*.png`, which
/// the apple workflow uploads).
final class IntegrationsUITests: XCTestCase {
    @MainActor
    func testIntegrationsTabListsTheFleetsBotsAndTheCatalog() throws {
        let app = XCUIApplication()
        app.launchEnvironment["HERDER_PROFILE"] = "integrations-\(UUID().uuidString)"
        app.launch()

        let explore = app.buttons["explore-demo"].firstMatch
        XCTAssertTrue(explore.waitForExistence(timeout: 15), "the empty state offers no demo")
        explore.tap()
        // While the demo replaces the empty state, both can show a tab bar for a moment.
        // Integrations is a tab of its own for owners, as the demo's user is.
        let tab = app.tabBars.buttons["Integrations"].firstMatch
        XCTAssertTrue(tab.waitForExistence(timeout: 10), "the demo has no Integrations tab")
        tab.tap()

        let bot = app.descendants(matching: .any)["bot-trash-can"].firstMatch
        XCTAssertTrue(bot.waitForExistence(timeout: 10), "Integrations does not list the trash-can bot")
        shoot(app, "ios-integrations")
        app.swipeUp()
        XCTAssertTrue(app.staticTexts["Coming soon"].firstMatch.exists, "the catalog has nothing coming soon")
        XCTAssertTrue(app.descendants(matching: .any)["integration-web-artifacts"].firstMatch.exists,
                      "the catalog has no web artifacts for the demo's hub")
        shoot(app, "ios-integrations-available")
        app.swipeDown()

        for _ in 0..<4 where !bot.isHittable { app.swipeDown() }
        bot.tap()
        let sam = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Sam'")).firstMatch
        XCTAssertTrue(sam.waitForExistence(timeout: 10), "trash-can's page lists none of its people")
        shoot(app, "ios-integrations-slack-bot")
        let back = app.navigationBars.buttons["BackButton"].firstMatch
        XCTAssertTrue(back.isHittable, "the demo banner covers trash-can's back button")
        back.tap()

        let install = app.descendants(matching: .any)["install-telegram"].firstMatch
        XCTAssertTrue(install.waitForExistence(timeout: 5), "the catalog offers no Telegram")
        for _ in 0..<6 where !install.isHittable { app.swipeUp() }
        install.tap()
        XCTAssertTrue(app.staticTexts["Create the Telegram bot"].waitForExistence(timeout: 10),
                      "Add Bot does not start on Telegram")
        shoot(app, "ios-integrations-install")
    }

    @MainActor
    private func shoot(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }
}
