import XCTest

/// The Suggestions page for the pull request: over the three example suggestions, and in the states they do not have.
/// Like `DesignShotsTests`, only the screenshot run sets the folder (`TEST_RUNNER_DESIGN_SHOTS_DIR`), and one launch
/// gives both themes.
final class SuggestionShotsTests: XCTestCase {
    private let app = XCUIApplication()
    private var folder = ""

    /// The Suggestions page over the three example suggestions, in both themes: the bar with the lightbulb and its
    /// count, each list, and the card of one suggestion of each list.
    func testSuggestionsForTheScreenshots() throws {
        guard let shots = ProcessInfo.processInfo.environment["DESIGN_SHOTS_DIR"] else {
            throw XCTSkip("Only the screenshot run.")
        }
        folder = shots
        app.launchArguments = ["--design-shots"]
        app.launch()
        app.tabBars.buttons["Settings"].tap()
        open("open-appearance")
        for theme in ["light", "dark"] {
            open("appearance-\(theme)")
            app.tabBars.buttons["Chat"].tap()
            let lightbulb = app.buttons["suggestions-button"]
            XCTAssertTrue(lightbulb.waitForExistence(timeout: 20))
            shot(theme, "6-suggestions-bar")
            lightbulb.tap()
            let rows = app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'suggestion-row-'"))
            let firstRow = rows.firstMatch
            XCTAssertTrue(firstRow.waitForExistence(timeout: 20))
            for (group, name) in [("New", "new"), ("In progress", "in-progress"), ("Done", "done")] {
                let chip = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", group)).firstMatch
                XCTAssertTrue(chip.waitForExistence(timeout: 10), group)
                chip.tap()
                shot(theme, "6-suggestions-\(name)")
                XCTAssertTrue(firstRow.waitForExistence(timeout: 10), group)
                firstRow.tap()
                XCTAssertTrue(app.descendants(matching: .any)["suggestion-card"].waitForExistence(timeout: 10))
                shot(theme, "6-suggestion-card-\(name)")
                app.swipeUp()
                shot(theme, "6-suggestion-card-\(name)-more")
                back()
            }
            back()
            app.tabBars.buttons["Settings"].tap()
        }
    }

    /// The buttons of the cards, in both themes: the card of a new suggestion has Do it, Close and Dismiss; after a
    /// press on Do it, which the example computer never takes, the card says it waits and the buttons are off. The
    /// cards of a suggestion in progress and of a done one have none. A press waits for good, so each theme is its own
    /// launch.
    func testSuggestionButtonsForTheScreenshots() throws {
        guard let shots = ProcessInfo.processInfo.environment["DESIGN_SHOTS_DIR"] else {
            throw XCTSkip("Only the screenshot run.")
        }
        folder = shots
        for theme in ["light", "dark"] {
            if app.state != .notRunning { app.terminate() }
            app.launchArguments = ["--design-shots"]
            app.launch()
            app.tabBars.buttons["Settings"].tap()
            open("open-appearance")
            open("appearance-\(theme)")
            app.tabBars.buttons["Chat"].tap()
            let lightbulb = app.buttons["suggestions-button"]
            XCTAssertTrue(lightbulb.waitForExistence(timeout: 20))
            lightbulb.tap()
            try checkButtons(theme)
        }
    }

    private var runButtons: XCUIElementQuery {
        app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'suggestion-run-'"))
    }

    private func openFirstCard(of group: String) {
        XCTAssertTrue(chip(group).waitForExistence(timeout: 10), group)
        chip(group).tap()
        XCTAssertTrue(suggestionRows.firstMatch.waitForExistence(timeout: 10), group)
        suggestionRows.firstMatch.tap()
        XCTAssertTrue(exists("suggestion-card"), group)
        app.swipeUp()
    }

    private func checkButtons(_ theme: String) throws {
        for group in ["In progress", "Done"] {
            openFirstCard(of: group)
            XCTAssertEqual(runButtons.count, 0, group)
            XCTAssertFalse(app.buttons["suggestion-close"].exists, group)
            XCTAssertFalse(app.buttons["suggestion-dismiss"].exists, group)
            back()
        }
        openFirstCard(of: "New")
        XCTAssertTrue(runButtons.firstMatch.waitForExistence(timeout: 10))
        XCTAssertTrue(runButtons.firstMatch.isEnabled)
        XCTAssertTrue(app.buttons["suggestion-close"].isEnabled)
        XCTAssertTrue(app.buttons["suggestion-dismiss"].isEnabled)
        XCTAssertFalse(app.descendants(matching: .any)["suggestion-waiting"].exists)
        shot(theme, "6-suggestion-buttons")
        runButtons.firstMatch.tap()
        XCTAssertTrue(exists("suggestion-waiting"))
        XCTAssertFalse(runButtons.firstMatch.isEnabled)
        XCTAssertFalse(app.buttons["suggestion-close"].isEnabled)
        XCTAssertFalse(app.buttons["suggestion-dismiss"].isEnabled)
        shot(theme, "6-suggestion-buttons-waiting")
        back()
    }

    /// The Suggestions page in the states the three example suggestions do not have, in both themes: a copy not read
    /// yet, a first read that failed, none at all, one that is done (no badge, an empty New list), twelve new ("9+")
    /// and a read that fails after the lists were read. Each state is its own launch (`--design-shots-suggestions=`);
    /// each is checked, not only pictured.
    func testSuggestionStatesForTheScreenshots() throws {
        guard let shots = ProcessInfo.processInfo.environment["DESIGN_SHOTS_DIR"] else {
            throw XCTSkip("Only the screenshot run.")
        }
        folder = shots
        for state in ["waiting", "first-read-failed", "nothing", "only-done", "many-new", "failed-after-read"] {
            if app.state != .notRunning { app.terminate() }
            app.launchArguments = ["--design-shots", "--design-shots-suggestions=\(state)"]
            app.launch()
            app.tabBars.buttons["Settings"].tap()
            open("open-appearance")
            for theme in ["light", "dark"] {
                open("appearance-\(theme)")
                app.tabBars.buttons["Chat"].tap()
                try checkSuggestions(state, theme)
                app.tabBars.buttons["Settings"].tap()
            }
        }
    }

    private var suggestionRows: XCUIElementQuery {
        app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'suggestion-row-'"))
    }

    private func chip(_ group: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", group)).firstMatch
    }

    private func exists(_ id: String, timeout: TimeInterval = 10) -> Bool {
        app.descendants(matching: .any)[id].waitForExistence(timeout: timeout)
    }

    /// Opens the page from the lightbulb, whose name is `label`, and checks what the page shows for `state`.
    private func checkSuggestions(_ state: String, _ theme: String) throws {
        let bulb = app.buttons["suggestions-button"]
        XCTAssertTrue(bulb.waitForExistence(timeout: 20), state)
        XCTAssertEqual(bulb.label, state == "many-new" ? "Suggestions, 12 new" : state == "failed-after-read"
            ? "Suggestions, 1 new" : "Suggestions", state)
        if state == "many-new" || state == "only-done" { shot(theme, "6-suggestions-\(state)-bar") }
        bulb.tap()
        switch state {
        case "waiting":
            XCTAssertTrue(app.activityIndicators.firstMatch.waitForExistence(timeout: 10))
            XCTAssertEqual(suggestionRows.count, 0)
            XCTAssertFalse(app.descendants(matching: .any)["suggestions-failure"].exists)
            shot(theme, "6-suggestions-waiting")
        case "first-read-failed":
            XCTAssertTrue(exists("suggestions-failure"))
            XCTAssertTrue(app.buttons["suggestions-try-again"].exists)
            XCTAssertEqual(suggestionRows.count, 0)
            shot(theme, "6-suggestions-first-read-failed")
        case "nothing":
            XCTAssertTrue(exists("suggestions-message"))
            XCTAssertTrue(app.descendants(matching: .any)["suggestions-message"].label.contains("No suggestions"))
            XCTAssertEqual(suggestionRows.count, 0)
            shot(theme, "6-suggestions-nothing")
        case "only-done":
            try checkOnlyDone(theme)
        case "many-new":
            XCTAssertTrue(suggestionRows.firstMatch.waitForExistence(timeout: 10))
            XCTAssertEqual(suggestionRows.count, 12)
            shot(theme, "6-suggestions-many-new")
        default:
            try checkFailedAfterRead(theme)
        }
        back()
    }

    /// One done suggestion: the New list is empty and says so, and the Done list has the one row.
    private func checkOnlyDone(_ theme: String) throws {
        // The page keeps the list that was chosen last, so the second theme starts on Done.
        XCTAssertTrue(chip("New").waitForExistence(timeout: 10))
        chip("New").tap()
        XCTAssertTrue(exists("suggestions-message"))
        XCTAssertTrue(app.descendants(matching: .any)["suggestions-message"].label.contains("Nothing new"))
        XCTAssertEqual(suggestionRows.count, 0)
        shot(theme, "6-suggestions-only-done")
        chip("Done").tap()
        XCTAssertTrue(suggestionRows.firstMatch.waitForExistence(timeout: 10))
        XCTAssertEqual(suggestionRows.count, 1)
    }

    /// The lists read, then a read fails: the reason and Try again show above the list and above an open card, the
    /// lists stay, and Try again leaves the card where it is.
    private func checkFailedAfterRead(_ theme: String) throws {
        XCTAssertTrue(suggestionRows.firstMatch.waitForExistence(timeout: 10))
        XCTAssertTrue(exists("suggestions-failure", timeout: 20))
        XCTAssertTrue(app.buttons["suggestions-try-again"].exists)
        XCTAssertTrue(suggestionRows.firstMatch.exists)
        shot(theme, "6-suggestions-failed-after-read-list")
        suggestionRows.firstMatch.tap()
        XCTAssertTrue(exists("suggestion-card"))
        XCTAssertTrue(exists("suggestions-failure"))
        shot(theme, "6-suggestions-failed-after-read-card")
        app.buttons["suggestions-try-again"].tap()
        XCTAssertTrue(exists("suggestion-card"))
        XCTAssertTrue(exists("suggestions-failure"))
        back()
    }

    private func shot(_ theme: String, _ name: String) {
        Thread.sleep(forTimeInterval: 1.5)
        let data = XCUIScreen.main.screenshot().pngRepresentation
        do {
            try data.write(to: URL(fileURLWithPath: "\(folder)/\(theme)-\(name).png"))
        } catch {
            XCTFail("The screenshot \(theme)-\(name) was not written: \(error)")
        }
    }

    private func back() { app.navigationBars.buttons.element(boundBy: 0).tap() }

    private func open(_ id: String) {
        let row = app.descendants(matching: .any)[id].firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 10), id)
        row.tap()
    }
}
