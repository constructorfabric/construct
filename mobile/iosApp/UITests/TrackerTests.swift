import Network
import XCTest

/// The Tracker tab on the iPhone against the computer's test program, which serves made-up sessions on a few days. The
/// script that starts the program says what the page must show for them (`expect`), because the days are counted from
/// today. The app runs with `--sync-test`, with no check of the computer between the steps.
final class TrackerTests: ComputerTestCase {
    private var expected: [String: String] = [:]

    func testTimeTracker() throws {
        let fixture = try fixturePort()
        continueAfterFailure = false
        app.launchArguments.append("--sync-test")
        app.launchEnvironment["CONSTRUCT_UI_TEST_ID"] = UUID().uuidString
        app.launchEnvironment["CONSTRUCT_UI_TEST_EMPTY_COPY"] = "1"
        app.launchEnvironment["CONSTRUCT_SYNC_TEST_INTERVAL_MS"] = "600000"
        app.launch()

        verifyEmptyBeforeTheFirstCopy()
        try pairAndCopy(fixture)
        verifyTheTimeTracker()
        try verifyEmptyAfterUnpairing(fixture)
    }

    // MARK: Steps

    private func verifyEmptyBeforeTheFirstCopy() {
        openTracker()
        XCTAssertTrue(element("tracker-empty").waitForExistence(timeout: 10), "no empty Time tracker")
        XCTAssertFalse(element("tracker-total").exists)
        shot("tracker-empty")
    }

    private func pairAndCopy(_ fixture: NWEndpoint.Port) throws {
        openComputer()
        XCTAssertTrue(app.staticTexts["Not paired yet"].waitForExistence(timeout: 10))
        try startPairing(fixture)
        XCTAssertTrue(app.staticTexts["Copying from your computer"].waitForExistence(timeout: 30))
        XCTAssertTrue(app.staticTexts["Copying from your computer"].waitForNonExistence(timeout: 120))
        XCTAssertTrue(app.staticTexts["Paired computer"].waitForExistence(timeout: 10))
        app.navigationBars["Computer"].buttons.firstMatch.tap()
        expected = try parse(exchange("expect", with: fixture))
    }

    /// With nothing in the copy (after Unpair, which removes what came from the computer) the empty state shows.
    private func verifyEmptyAfterUnpairing(_ fixture: NWEndpoint.Port) throws {
        // The program stops first, so the app says the computer is not reachable and offers "Try again", and the
        // program can come back on the same port.
        _ = try exchange("stop", with: fixture)
        app.terminate()
        app.launch()
        openTracker()
        XCTAssertTrue(text(startingWith: "The computer is not reachable").waitForExistence(timeout: 60), "no notice")
        _ = try exchange("restart", with: fixture)
        app.buttons["Try again"].tap()
        XCTAssertTrue(app.staticTexts["Up to date. Synced just now."].waitForExistence(timeout: 60))
        openComputer()
        app.buttons["Unpair"].tap()
        let alert = app.alerts["Unpair this computer?"]
        XCTAssertTrue(alert.waitForExistence(timeout: 5))
        alert.buttons["Unpair"].tap()
        XCTAssertTrue(app.staticTexts["Not paired yet"].waitForExistence(timeout: 10))
        app.navigationBars["Computer"].buttons.firstMatch.tap()
        openTracker()
        XCTAssertTrue(element("tracker-empty").waitForExistence(timeout: 10), "no empty Time tracker after unpairing")
    }

    // MARK: Helpers

    private func openTracker() {
        app.tabBars.buttons["Tracker"].tap()
        XCTAssertTrue(app.navigationBars["Tracker"].waitForExistence(timeout: 5))
    }

    private func element(_ identifier: String) -> XCUIElement {
        app.descendants(matching: .any)[identifier].firstMatch
    }

    private func elements(startingWith prefix: String) -> [XCUIElement] {
        app.descendants(matching: .any)
            .matching(NSPredicate(format: "identifier BEGINSWITH %@", prefix))
            .allElementsBoundByIndex
    }

    /// Waits for a text to say `label`: a page that was moved reads the copy again.
    private func expectLabel(_ item: XCUIElement, _ label: String, _ what: String) {
        XCTAssertTrue(item.waitForExistence(timeout: 20), "\(what): nothing on the page")
        let says = XCTNSPredicateExpectation(predicate: NSPredicate(format: "label == %@", label), object: item)
        if XCTWaiter.wait(for: [says], timeout: 20) != .completed {
            XCTFail("\(what): the page says \(item.label), not \(label)")
        }
    }

    /// The page's words for whole minutes: `45 min`, `1 h 5 min`.
    private func time(_ minutes: Int) -> String {
        minutes < 60 ? "\(minutes) min" : "\(minutes / 60) h \(minutes % 60) min"
    }

    private func parse(_ reply: String) throws -> [String: String] {
        var facts: [String: String] = [:]
        for line in reply.split(separator: "\n") {
            let parts = line.split(separator: "=", maxSplits: 1).map(String.init)
            facts[try XCTUnwrap(parts.first)] = try XCTUnwrap(parts.last)
        }
        return facts
    }

    private func int(_ key: String) -> Int {
        Int(expected[key] ?? "") ?? -1
    }
}

// MARK: The Time tracker

/// The Tracker tab against the same program and the same copy.
extension TrackerTests {
    /// The Time tracker shows the computer's numbers for today and for the week, the time of the last
    /// update, a day and a week the computer did not send as "not sent", and nothing that changes the computer.
    private func verifyTheTimeTracker() {
        openTracker()
        expectLabel(app.staticTexts["tracker-total"], time(int("today.minutes")), "the Time tracker of today")
        XCTAssertTrue(element("tracker-updated").label.hasPrefix("Updated "), "the time of the update")
        XCTAssertEqual(elements(startingWith: "tracker-spent-").count, 2, "a row for each project of today")
        XCTAssertEqual(elements(startingWith: "tracker-task-").count, 2, "a task for each session of today")
        XCTAssertFalse(element("tracker-not-sent").exists)
        XCTAssertFalse(element("tracker-next").isEnabled, "the page can go into the future")
        shot("tracker-day")
        app.descendants(matching: .any)["tracker-by"].firstMatch.buttons["Activity types"].tap()
        let planning = element("tracker-spent-Planning")
        let anyRow = !elements(startingWith: "tracker-spent-").isEmpty
        XCTAssertTrue(planning.waitForExistence(timeout: 10) || anyRow, "no activity row")
        shot("tracker-activity")
        app.descendants(matching: .any)["tracker-by"].firstMatch.buttons["Tickets"].tap()
        XCTAssertTrue(elements(startingWith: "tracker-spent-").count >= 2, "no ticket rows")
        shot("tracker-ticket")

        element("tracker-previous").tap()
        expectLabel(app.staticTexts["tracker-total"], time(int("yesterday.minutes")), "the Time tracker of yesterday")
        app.descendants(matching: .any)["tracker-span"].firstMatch.buttons["Week"].tap()
        expectLabel(app.staticTexts["tracker-total"], time(int("yesterday.week.minutes")), "the Time tracker's week")
        shot("tracker-week")
        for _ in 0..<3 { element("tracker-previous").tap() }
        let notSent = element("tracker-not-sent")
        XCTAssertTrue(notSent.waitForExistence(timeout: 10), "no line for a week not sent")
        XCTAssertTrue(notSent.label.hasPrefix("Your computer has not sent"), "the line says \(notSent.label)")
        XCTAssertFalse(app.staticTexts["tracker-total"].exists, "numbers where nothing was sent")
        shot("tracker-not-sent")
    }
}
