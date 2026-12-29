import XCTest

/// Integrations opens from Hub, here inside the demo, whose devbox runs the Slack bots
/// `trash-can` and `acme-ops`: one row each for Slack, Telegram and web artifacts; Slack's page
/// lists both bots and opens `trash-can`'s page; Telegram, with none, offers Set up, which opens
/// Add Bot. Attaches each as a screenshot (`ios-integrations*.png`, which the apple workflow
/// uploads).
final class IntegrationsUITests: XCTestCase {
    @MainActor
    func testIntegrationsHasOneRowPerIntegration() throws {
        let app = XCUIApplication()
        app.launchEnvironment["HERDER_PROFILE"] = "integrations-\(UUID().uuidString)"
        app.launch()

        let explore = app.buttons["explore-demo"].firstMatch
        XCTAssertTrue(explore.waitForExistence(timeout: 15), "the empty state offers no demo")
        explore.tap()
        XCTAssertTrue(app.buttons["leave-demo"].waitForExistence(timeout: 10), "the demo did not open")
        app.select(tab: "Hub")
        // Hub links to it for owners, as the demo's user is.
        let link = app.buttons["integrations-link"].firstMatch
        XCTAssertTrue(link.waitForExistence(timeout: 10), "Hub does not link to Integrations")
        for _ in 0..<5 where !link.isHittable { app.swipeUp() }
        link.tap()

        let slack = app.descendants(matching: .any)["integration-slack"].firstMatch
        XCTAssertTrue(slack.waitForExistence(timeout: 10), "Integrations has no Slack row")
        XCTAssertTrue(app.descendants(matching: .any)["integration-telegram"].firstMatch.exists, "Integrations has no Telegram row")
        XCTAssertTrue(app.descendants(matching: .any)["integration-web-artifacts"].firstMatch.exists,
                      "Integrations has no web artifacts row")
        XCTAssertTrue(app.staticTexts["Coming soon"].firstMatch.exists, "the catalog has nothing coming soon")
        // Its bots are on Slack's page, not rows of their own.
        XCTAssertFalse(app.descendants(matching: .any)["bot-trash-can"].firstMatch.exists, "Integrations lists a bot of its own")
        shoot(app, "ios-integrations")

        slack.tap()
        let bot = app.descendants(matching: .any)["bot-trash-can"].firstMatch
        XCTAssertTrue(bot.waitForExistence(timeout: 10), "Slack's page does not list the trash-can bot")
        XCTAssertTrue(app.descendants(matching: .any)["bot-acme-ops"].firstMatch.exists, "Slack's page does not list acme-ops")
        shoot(app, "ios-integrations-slack")
        bot.tap()
        let sam = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Sam'")).firstMatch
        XCTAssertTrue(sam.waitForExistence(timeout: 10), "trash-can's page lists none of its people")
        shoot(app, "ios-integrations-slack-bot")
        for _ in 0..<2 {
            let back = app.navigationBars.buttons["BackButton"].firstMatch
            XCTAssertTrue(back.waitForExistence(timeout: 5) && back.isHittable, "the demo banner covers the back button")
            back.tap()
        }

        let setUp = app.descendants(matching: .any)["set-up-telegram"].firstMatch
        XCTAssertTrue(setUp.waitForExistence(timeout: 5), "Telegram, with no bots, offers no Set up")
        setUp.tap()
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
