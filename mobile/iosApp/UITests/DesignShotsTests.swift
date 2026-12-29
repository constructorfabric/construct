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

    /// The Settings list and the pages below it, in both themes: the list, Model, Status, Appearance, and the feedback
    /// sheet Send feedback opens.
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
            app.swipeUp()
            shot(theme, "5-settings-help")
            open("open-feedback")
            XCTAssertTrue(app.textFields["feedback-text"].waitForExistence(timeout: 20))
            shot(theme, "5-settings-feedback")
            open("feedback-close")
            app.swipeDown()
            open("open-model")
            shot(theme, "5-settings-model")
            back()
            open("open-computer")
            shot(theme, "5-settings-status")
            back()
        }
    }

    /// The feedback window a shake opens, in both themes: empty, with the contact email not an address yet, filled in,
    /// and after the service refused it.
    func testFeedbackSheetForTheScreenshots() throws {
        guard let shots = ProcessInfo.processInfo.environment["DESIGN_SHOTS_DIR"] else {
            throw XCTSkip("Only the screenshot run.")
        }
        folder = shots
        for theme in ["light", "dark"] {
            app.launchArguments = ["--design-shots", "--design-shots-shake", "-appearance", theme]
            app.launch()
            let text = app.textFields["feedback-text"]
            XCTAssertTrue(text.waitForExistence(timeout: 20))
            shot(theme, "6-feedback")
            app.descendants(matching: .any)["feedback-like"].firstMatch.tap()
            app.buttons["feedback-contact"].tap()
            let email = app.textFields["feedback-email"]
            XCTAssertTrue(email.waitForExistence(timeout: 20))
            email.tap()
            email.typeText("ada@example")
            shot(theme, "6-feedback-contact-invalid")
            email.typeText(".com")
            text.tap()
            text.typeText("The tracker is easy to read.")
            shot(theme, "6-feedback-filled")
            app.buttons["feedback-send"].tap()
            XCTAssertTrue(app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'was not sent'")).firstMatch
                .waitForExistence(timeout: 20))
            shot(theme, "6-feedback-failed")
            app.terminate()
        }
    }

    /// The editor of the feedback screenshot, in both themes: a highlight box and a marker stroke drawn, a stroke drawn
    /// while zoomed in, a crop being made, and the window after Done with the marked screenshot in its row.
    func testFeedbackEditorForTheScreenshots() throws {
        guard let shots = ProcessInfo.processInfo.environment["DESIGN_SHOTS_DIR"] else {
            throw XCTSkip("Only the screenshot run.")
        }
        folder = shots
        for theme in ["light", "dark"] {
            app.launchArguments = ["--design-shots", "--design-shots-shake", "-appearance", theme]
            app.launch()
            let edit = app.buttons["feedback-markup"]
            XCTAssertTrue(edit.waitForExistence(timeout: 20))
            edit.tap()
            let canvas = app.descendants(matching: .any)["editor-canvas"]
            XCTAssertTrue(canvas.waitForExistence(timeout: 10))
            let spot = { (across: CGFloat, down: CGFloat) in
                canvas.coordinate(withNormalizedOffset: CGVector(dx: across, dy: down))
            }
            spot(0.15, 0.2).press(forDuration: 0.1, thenDragTo: spot(0.85, 0.32))
            app.buttons["editor-marker"].tap()
            spot(0.2, 0.5).press(forDuration: 0.1, thenDragTo: spot(0.8, 0.52))
            shot(theme, "6-feedback-editor")
            canvas.pinch(withScale: 2, velocity: 1)
            XCTAssertNotEqual(app.buttons["editor-zoom"].label, "Zoom 100%, fit the screenshot")
            spot(0.4, 0.7).press(forDuration: 0.1, thenDragTo: spot(0.6, 0.75))
            shot(theme, "6-feedback-editor-zoomed")
            app.buttons["editor-zoom"].tap()
            app.buttons["editor-crop"].tap()
            spot(0.98, 0.99).press(forDuration: 0.1, thenDragTo: spot(0.9, 0.75))
            shot(theme, "6-feedback-editor-crop")
            app.buttons["editor-done"].tap()
            let summary = app.staticTexts["feedback-screenshot-summary"]
            XCTAssertTrue(summary.waitForExistence(timeout: 10))
            XCTAssertTrue(summary.label.hasPrefix("3 marks added, cropped."), summary.label)
            shot(theme, "6-feedback-marked")
            app.terminate()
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
    /// finds none, then the pages of a project, a person and a company.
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
    /// as far down as the longest page goes. The bar's Back button returns to the list.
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
        menuShot(theme, kind)
        for step in 1...4 {
            app.swipeUp()
            shot(theme, "4-thing-\(kind)-\(step)")
        }
        app.navigationBars.buttons["Memory"].tap()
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

private extension DesignShotsTests {
    /// The menu of a thing's page. A touch above it closes it.
    func menuShot(_ theme: String, _ kind: String) {
        app.buttons["thing-more"].tap()
        shot(theme, "4-thing-\(kind)-menu")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3)).tap()
    }
}
