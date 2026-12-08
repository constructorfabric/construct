import XCTest

final class MovingBetweenPagesTests: XCTestCase {
    private let titles = ["Chat", "Glasshouse", "Tracker", "Memory", "Settings"]
    private let app = XCUIApplication()

    /// The row of the sample project on the Memory page; the row is one button whose label starts with its name.
    private var projectRow: XCUIElement {
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Construct Browser onboarding")).firstMatch
    }

    override func setUp() {
        continueAfterFailure = false
        app.launch()
    }

    func testTheTabBarHasTheFivePagesInOrder() {
        XCTAssertEqual(app.tabBars.buttons.allElementsBoundByIndex.map(\.label), titles)
    }

    func testEveryTabShowsItsPageAndKeepsItsTitleOffTheScreen() {
        for title in titles {
            app.tabBars.buttons[title].tap()
            XCTAssertTrue(app.tabBars.buttons[title].isSelected, "\(title) is not selected")
            if title == "Glasshouse" {
                XCTAssertTrue(app.buttons["glasshouse-host"].waitForExistence(timeout: 5), "no address bar")
            } else {
                XCTAssertTrue(app.firstScreen(title).waitForExistence(timeout: 5), "no screen titled \(title)")
                XCTAssertEqual(
                    app.navigationBars[title].exists, title == "Chat",
                    "\(title) has the wrong bar: only a page with actions has one"
                )
            }
        }
    }

    /// A phone that is not paired has no computer to sync with, so no page tells anything about one, and no page has a
    /// line for the connection: the Settings page only has its Computer row.
    func testNoPageTellsAboutTheComputerWhenThePhoneIsNotPaired() {
        for title in titles {
            app.tabBars.buttons[title].tap()
            let page = title == "Glasshouse" ? app.buttons["glasshouse-host"] : app.firstScreen(title)
            XCTAssertTrue(page.waitForExistence(timeout: 5), "\(title) did not open")
            XCTAssertFalse(app.staticTexts["Syncing with your computer."].exists, "a sync notice on \(title)")
            let unreachable = NSPredicate(format: "label BEGINSWITH %@", "The computer is not reachable")
            XCTAssertFalse(app.staticTexts.matching(unreachable).firstMatch.exists, "a notice on \(title)")
            if title != "Settings" {
                XCTAssertFalse(app.staticTexts["Not paired"].exists, "a connection line on \(title)")
            }
        }
    }

    func testMemoryShowsItsListAndAnotherPageDoesNot() {
        app.tabBars.buttons["Memory"].tap()
        XCTAssertTrue(projectRow.waitForExistence(timeout: 5), "Memory shows no thing")
        app.tabBars.buttons["Tracker"].tap()
        XCTAssertTrue(app.firstScreen("Tracker").waitForExistence(timeout: 5))
        XCTAssertFalse(projectRow.exists, "Tracker shows the list of Memory")
    }

    /// The sample copy has one open action past its day, so the Memory tab counts one from the start, before Memory is
    /// opened, and no other tab counts anything.
    func testTheMemoryTabCountsWhatIsOverdue() {
        let memory = app.tabBars.buttons["Memory"]
        XCTAssertTrue(memory.waitForExistence(timeout: 5))
        let counted = NSPredicate(format: "value CONTAINS %@", "1")
        expectation(for: counted, evaluatedWith: memory)
        waitForExpectations(timeout: 5)
        for title in titles where title != "Memory" {
            XCTAssertEqual(app.tabBars.buttons[title].value as? String ?? "", "", "\(title) counts something")
        }
    }

    /// Ask Construct on a thing's page opens Chat with a new chat about the thing in the composer, even when Chat was
    /// never opened before.
    func testAskConstructOpensAChatAboutTheThing() {
        app.tabBars.buttons["Memory"].tap()
        XCTAssertTrue(projectRow.waitForExistence(timeout: 5), "Memory shows no thing")
        projectRow.tap()
        let ask = app.buttons["thing-ask"]
        XCTAssertTrue(ask.waitForExistence(timeout: 5), "the page has no Ask Construct")
        ask.tap()
        XCTAssertTrue(app.tabBars.buttons["Chat"].isSelected, "Ask Construct did not open Chat")
        let composer = app.descendants(matching: .any)["chat-composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 5), "Chat has no composer")
        XCTAssertEqual(composer.value as? String, "About “Construct Browser onboarding”: ")
    }
}
