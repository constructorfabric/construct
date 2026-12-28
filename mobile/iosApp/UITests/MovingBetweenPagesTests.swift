import XCTest

final class MovingBetweenPagesTests: XCTestCase {
    private let titles = ["Chat", "Glasshouse", "Tracker", "Memory", "Settings"]
    private let app = XCUIApplication()

    /// The row of the sample project on the Memory page; the row is one button whose label starts with its name.
    private var projectRow: XCUIElement {
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Construct onboarding")).firstMatch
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

    /// Send feedback at the bottom of Settings opens the sheet a shake opens, and closing it goes back to Settings.
    func testSendFeedbackInSettingsOpensTheFeedbackSheet() {
        app.tabBars.buttons["Settings"].tap()
        let row = app.buttons["open-feedback"]
        XCTAssertTrue(row.waitForExistence(timeout: 5), "Settings has no Send feedback")
        row.tap()
        XCTAssertTrue(app.textFields["feedback-text"].waitForExistence(timeout: 5), "the feedback sheet did not open")
        app.buttons["feedback-close"].tap()
        XCTAssertTrue(row.waitForExistence(timeout: 5), "closing the sheet did not go back to Settings")
    }

    /// "You may contact me about this" shows the email field, Send waits for an address while it is on, and the line
    /// under the form says what else is sent.
    func testTheContactToggleShowsTheEmailAndSendWaitsForAnAddress() {
        app.tabBars.buttons["Settings"].tap()
        app.buttons["open-feedback"].tap()
        let text = app.textFields["feedback-text"]
        XCTAssertTrue(text.waitForExistence(timeout: 5), "the feedback sheet did not open")
        let also = app.descendants(matching: .any)["feedback-also-sends"]
        XCTAssertTrue(also.label.hasSuffix("· Settings page"), also.label)
        XCTAssertFalse(app.textFields["feedback-email"].exists)

        app.buttons["feedback-contact"].tap()
        let email = app.textFields["feedback-email"]
        XCTAssertTrue(email.waitForExistence(timeout: 5), "no email field")
        email.tap()
        email.typeText("ada@example")
        XCTAssertTrue(app.staticTexts["feedback-email-error"].waitForExistence(timeout: 5))
        text.tap()
        text.typeText("Hi")
        let send = app.buttons["feedback-send"]
        XCTAssertFalse(send.isEnabled, "Send is on without an address")
        email.tap()
        email.typeText(".test")
        XCTAssertFalse(app.staticTexts["feedback-email-error"].exists)
        XCTAssertTrue(send.isEnabled)
    }

    /// A like alone is enough to send, as a text is.
    func testALikeAloneTurnsSendOn() {
        app.tabBars.buttons["Settings"].tap()
        app.buttons["open-feedback"].tap()
        let send = app.buttons["feedback-send"]
        XCTAssertTrue(send.waitForExistence(timeout: 5), "the feedback window did not open")
        XCTAssertFalse(send.isEnabled)
        app.buttons["feedback-like"].tap()
        XCTAssertTrue(send.isEnabled)
    }

    /// Two fingers zoom the screenshot in the editor, and the zoom button goes back to 100%.
    func testAPinchZoomsTheScreenshotInTheEditor() {
        app.tabBars.buttons["Settings"].tap()
        app.buttons["open-feedback"].tap()
        let edit = app.buttons["feedback-markup"]
        XCTAssertTrue(edit.waitForExistence(timeout: 5), "no screenshot to edit")
        edit.tap()
        let canvas = app.descendants(matching: .any)["editor-canvas"]
        XCTAssertTrue(canvas.waitForExistence(timeout: 5))
        let zoom = app.buttons["editor-zoom"]
        XCTAssertEqual(zoom.label, "Zoom 100%, fit the screenshot")
        canvas.pinch(withScale: 2.5, velocity: 1)
        XCTAssertNotEqual(zoom.label, "Zoom 100%, fit the screenshot")
        zoom.tap()
        XCTAssertEqual(zoom.label, "Zoom 100%, fit the screenshot")
        app.buttons["editor-cancel"].tap()
        XCTAssertTrue(edit.waitForExistence(timeout: 5))
    }

    /// A thing's page is pushed over the list as any iPhone page is: the bar's Memory button and a swipe from the left
    /// edge both go back to the list.
    func testAThingIsPushedOverTheListAndGoesBackWithTheBarOrASwipe() {
        app.tabBars.buttons["Memory"].tap()
        XCTAssertTrue(projectRow.waitForExistence(timeout: 5), "Memory shows no thing")
        let ask = app.buttons["thing-ask"]

        projectRow.tap()
        XCTAssertTrue(ask.waitForExistence(timeout: 5), "the thing's page did not open")
        let back = app.navigationBars.buttons["Memory"]
        XCTAssertTrue(back.waitForExistence(timeout: 5), "the page has no bar with a way back to Memory")
        back.tap()
        XCTAssertTrue(projectRow.waitForExistence(timeout: 5), "the bar's button did not go back to the list")

        projectRow.tap()
        XCTAssertTrue(ask.waitForExistence(timeout: 5), "the thing's page did not open again")
        let edge = app.coordinate(withNormalizedOffset: CGVector(dx: 0.01, dy: 0.5))
        edge.press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.5)))
        XCTAssertTrue(projectRow.waitForExistence(timeout: 5), "a swipe from the edge did not go back to the list")
        XCTAssertFalse(ask.exists, "the thing's page is still on screen")
    }

    /// Back from a thing opened low on another page returns to that page where the person left it, not to its top.
    func testBackFromALinkedThingKeepsThePageWhereItWas() {
        app.terminate()
        app.launchArguments = ["--design-shots", "--design-shots-memory"]
        app.launch()
        app.tabBars.buttons["Memory"].tap()
        XCTAssertTrue(projectRow.waitForExistence(timeout: 10), "Memory shows no thing")
        projectRow.tap()
        let ask = app.buttons["thing-ask"]
        XCTAssertTrue(ask.waitForExistence(timeout: 5), "the thing's page did not open")
        for _ in 0..<8 { app.swipeUp() }
        let links = app.buttons.matching(identifier: "thing-link")
        guard let link = links.allElementsBoundByIndex.last(where: \.isHittable) else {
            return XCTFail("no linked thing at the bottom of the page")
        }
        let label = link.label
        link.tap()
        let back = app.navigationBars.buttons.element(boundBy: 0)
        XCTAssertTrue(back.waitForExistence(timeout: 5), "the linked thing has no way back")
        back.tap()

        let again = links.matching(NSPredicate(format: "label == %@", label)).firstMatch
        XCTAssertTrue(again.waitForExistence(timeout: 5), "the page under is gone")
        Thread.sleep(forTimeInterval: 1)
        XCTAssertTrue(again.isHittable, "the page under went back to its top")
        XCTAssertFalse(ask.isHittable, "the page under shows its top")
    }

    /// The metrics of a thing sit two to a row, and the two of a row are as tall as each other, as on the computer.
    func testTheMetricsOfARowAreEquallyTall() {
        app.terminate()
        app.launchArguments = ["--design-shots", "--design-shots-memory"]
        app.launch()
        app.tabBars.buttons["Memory"].tap()
        XCTAssertTrue(projectRow.waitForExistence(timeout: 10), "Memory shows no thing")
        projectRow.tap()
        let tiles = app.descendants(matching: .any).matching(identifier: "thing-metric")
        for _ in 0..<8 where !(tiles.firstMatch.exists && tiles.firstMatch.isHittable) { app.swipeUp(velocity: .slow) }
        let frames = tiles.allElementsBoundByIndex.map(\.frame)
        XCTAssertEqual(frames.count, 4, "the page shows no four metrics")
        let rows = Dictionary(grouping: frames) { Int($0.minY.rounded()) }
        XCTAssertEqual(rows.count, 2, "the metrics are not two to a row")
        for row in rows.values {
            let heights = Set(row.map { Int($0.height.rounded()) })
            XCTAssertEqual(heights.count, 1, "a row has metrics of two heights: \(row)")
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
        XCTAssertEqual(composer.value as? String, "About “Construct onboarding”: ")
    }

    /// The menu of a thing's page has Ask Construct too: it closes and opens a chat about the thing.
    func testAskConstructInTheMenuOfAThingOpensAChatAboutIt() {
        app.tabBars.buttons["Memory"].tap()
        XCTAssertTrue(projectRow.waitForExistence(timeout: 5), "Memory shows no thing")
        projectRow.tap()
        let more = app.buttons["thing-more"]
        XCTAssertTrue(more.waitForExistence(timeout: 5), "the page has no menu")
        more.tap()
        let ask = app.buttons["thing-menu-ask"]
        XCTAssertTrue(ask.waitForExistence(timeout: 5), "the menu has no Ask Construct")
        ask.tap()
        let composer = app.descendants(matching: .any)["chat-composer"].firstMatch
        XCTAssertTrue(composer.waitForExistence(timeout: 5), "the menu did not open Chat")
        XCTAssertEqual(composer.value as? String, "About “Construct onboarding”: ")
        XCTAssertFalse(ask.exists, "the menu is still on screen")
    }
}
