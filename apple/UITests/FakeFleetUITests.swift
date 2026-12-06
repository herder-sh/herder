import XCTest

/// Launches the app on the fake daemons (`XCUIApplication.launchOnFakeFleet`), which it joins
/// on its own, and checks both connect.
final class FakeFleetUITests: XCTestCase {
    @MainActor
    func testTheAppJoinsEveryFakeMachine() throws {
        let app = XCUIApplication()
        try app.launchOnFakeFleet()

        // The Board, which no longer leads to Pull Requests.
        XCTAssertTrue(app.navigationBars["Sessions"].waitForExistence(timeout: 15))
        // The Board says "1 of 2 machines connected" only while one is not; once both are joined
        // the line goes.
        let notAll = app.staticTexts.matching(NSPredicate(format: "label ENDSWITH 'machines connected'")).firstMatch
        let joined = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: notAll)
        XCTAssertEqual(XCTWaiter().wait(for: [joined], timeout: 15), .completed, "a fake machine never connected")
        let prs = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Pull Requests'")).firstMatch
        XCTAssertFalse(prs.exists, "the Board still leads to Pull Requests")
    }
}
