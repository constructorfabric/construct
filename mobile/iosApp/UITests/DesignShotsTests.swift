import XCTest

/// A screenshot of each page of the new design in the light and the dark theme, for the pull request. Only the
/// screenshot run sets the folder (`TEST_RUNNER_DESIGN_SHOTS_DIR`). The tour runs light first, then picks Dark on the
/// Appearance page and runs again, so one launch gives both themes. The Glasshouse page is a secure window, so it
/// cannot be captured.
final class DesignShotsTests: XCTestCase {
    private let app = XCUIApplication()
    private var folder = ""

    func testEveryPageForTheScreenshots() throws {
        guard let shots = ProcessInfo.processInfo.environment["DESIGN_SHOTS_DIR"] else {
            throw XCTSkip("Only the screenshot run.")
        }
        folder = shots
        app.launchArguments = ["--design-shots"]
        app.launch()
        app.tabBars.buttons["Settings"].tap()
        open("open-appearance")
        open("appearance-light")
        tour("light")
        open("appearance-dark")
        tour("dark")
    }

    /// The Settings list and the pages below it, in both themes: the list, Model, Status and Appearance.
    func testSettingsForTheScreenshots() throws {
        guard let shots = ProcessInfo.processInfo.environment["DESIGN_SHOTS_DIR"] else {
            throw XCTSkip("Only the screenshot run.")
        }
        folder = shots
        app.launchArguments = ["--design-shots"]
        app.launch()
        app.tabBars.buttons["Settings"].tap()
        for theme in ["light", "dark"] {
            open("open-appearance")
            open("appearance-\(theme)")
            shot(theme, "5-settings-appearance")
            back()
            XCTAssertTrue(app.descendants(matching: .any)["settings-footer"].waitForExistence(timeout: 20))
            shot(theme, "5-settings")
            open("open-model")
            shot(theme, "5-settings-model")
            back()
            open("open-computer")
            shot(theme, "5-settings-status")
            back()
        }
    }

    /// The Tracker of a computer that has sent nothing yet, in both themes.
    func testTrackerWithNothingForTheScreenshots() throws {
        guard let shots = ProcessInfo.processInfo.environment["DESIGN_SHOTS_DIR"] else {
            throw XCTSkip("Only the screenshot run.")
        }
        folder = shots
        app.launchArguments = ["--design-shots", "--design-shots-nothing"]
        app.launch()
        app.tabBars.buttons["Settings"].tap()
        open("open-appearance")
        for theme in ["light", "dark"] {
            open("appearance-\(theme)")
            app.tabBars.buttons["Tracker"].tap()
            XCTAssertTrue(app.descendants(matching: .any)["tracker-empty"].waitForExistence(timeout: 20))
            shot(theme, "2-tracker-nothing")
            app.tabBars.buttons["Settings"].tap()
        }
    }

    /// The Memory tab over a full example profile, in both themes.
    func testMemoryForTheScreenshots() throws {
        guard let shots = ProcessInfo.processInfo.environment["DESIGN_SHOTS_DIR"] else {
            throw XCTSkip("Only the screenshot run.")
        }
        folder = shots
        app.launchArguments = ["--design-shots", "--design-shots-memory"]
        app.launch()
        app.tabBars.buttons["Settings"].tap()
        open("open-appearance")
        for theme in ["light", "dark"] {
            open("appearance-\(theme)")
            memoryTour(theme)
            app.tabBars.buttons["Settings"].tap()
        }
    }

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

    private func tour(_ theme: String) {
        app.tabBars.buttons["Chat"].tap()
        shot(theme, "1-chat")
        app.navigationBars.buttons["Chat history"].tap()
        shot(theme, "1-chat-history")
        back()

        trackerTour(theme)

        app.tabBars.buttons["Settings"].tap()
        // A second tap on the open tab goes back to the root of its page, where the tour left a pushed one.
        app.tabBars.buttons["Settings"].tap()
        XCTAssertTrue(app.descendants(matching: .any)["open-model"].waitForExistence(timeout: 20))
        shot(theme, "5-settings")
        open("open-collection")
        shot(theme, "5-settings-collection")
        back()
        open("open-model")
        shot(theme, "5-settings-model")
        back()
        open("open-setup")
        shot(theme, "5-settings-dashboard")
        back()
        open("open-appearance")
        shot(theme, "5-settings-appearance")
    }

    /// The Memory tab as the design shows it: every thing, one kind alone, a search that finds two things and one that
    /// finds none.
    private func memoryTour(_ theme: String) {
        app.tabBars.buttons["Memory"].tap()
        let search = app.textFields["memory-search"]
        XCTAssertTrue(search.waitForExistence(timeout: 20))
        shot(theme, "4-memory")
        let projects = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Projects'")).firstMatch
        XCTAssertTrue(projects.waitForExistence(timeout: 10))
        projects.tap()
        shot(theme, "4-memory-kind")
        projects.tap()
        for (query, name) in [("roadmap", "4-memory-search"), ("zzzz", "4-memory-nothing")] {
            search.tap()
            search.typeText(query)
            search.typeText("\n")
            shot(theme, name)
            search.tap()
            search.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: query.count))
            search.typeText("\n")
        }
        for (query, kind) in [("Q1 roadmap", "project"), ("Maria Lopez", "person"), ("Recallio", "company")] {
            thingTour(theme, query: query, kind: kind)
        }
    }

    /// The page of a project, a person and a company: its top, then one shot after each of four swipes up, which is
    /// as far down as the longest page goes. The Back button returns to the list.
    private func thingTour(_ theme: String, query: String, kind: String) {
        let search = app.textFields["memory-search"]
        search.tap()
        search.typeText(query)
        search.typeText("\n")
        let card = app.buttons.matching(NSPredicate(format: "label CONTAINS %@", query)).firstMatch
        XCTAssertTrue(card.waitForExistence(timeout: 10), query)
        card.tap()
        let page = app.descendants(matching: .any)["thing-page"].firstMatch
        XCTAssertTrue(page.waitForExistence(timeout: 10))
        shot(theme, "4-thing-\(kind)-0")
        for step in 1...4 {
            app.swipeUp()
            shot(theme, "4-thing-\(kind)-\(step)")
        }
        app.buttons["thing-back"].tap()
        XCTAssertTrue(search.waitForExistence(timeout: 10))
        search.tap()
        search.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: query.count))
        search.typeText("\n")
    }

    /// The Tracker tab on a day and on a week, its tickets and its Plan.
    private func trackerTour(_ theme: String) {
        app.tabBars.buttons["Tracker"].tap()
        XCTAssertTrue(app.staticTexts["Time spent"].waitForExistence(timeout: 20))
        shot(theme, "2-tracker")
        let span = app.descendants(matching: .any)["tracker-span"].firstMatch
        span.buttons["Week"].tap()
        shot(theme, "2-tracker-week")
        span.buttons["Day"].tap()
        app.swipeUp()
        app.swipeUp()
        shot(theme, "2-tracker-more")
        let ticket = app.buttons["tracker-ticket-0"]
        if ticket.waitForExistence(timeout: 5) {
            ticket.tap()
            shot(theme, "2-tracker-ticket")
            back()
        }
        app.swipeDown()
        app.swipeDown()
        app.buttons["Plan"].firstMatch.tap()
        shot(theme, "3-plan")
        app.buttons["My tracker"].firstMatch.tap()
    }
}
