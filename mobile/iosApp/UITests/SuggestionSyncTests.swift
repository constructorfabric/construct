import Network
import XCTest

/// The buttons of a suggestion's card against the computer's test program, which has three suggestions, runs the first
/// and the last and refuses to run the second. The app checks the computer by itself only every ten minutes in this
/// run, so what a press changes within seconds was sent because of the press.
final class SuggestionSyncTests: ComputerTestCase {
    private let working = "Construct is working on it."

    func testPressesGoToTheComputer() throws {
        let fixture = try fixturePort()
        continueAfterFailure = false
        app.launchArguments.append("--sync-test")
        app.launchEnvironment["CONSTRUCT_UI_TEST_ID"] = UUID().uuidString
        app.launchEnvironment["CONSTRUCT_UI_TEST_EMPTY_COPY"] = "1"
        app.launchEnvironment["CONSTRUCT_SYNC_TEST_INTERVAL_MS"] = "600000"
        app.launch()
        openComputer()
        try startPairing(fixture)
        XCTAssertTrue(app.staticTexts["Paired computer"].waitForExistence(timeout: 60))
        XCTAssertTrue(app.staticTexts["Copying from your computer"].waitForNonExistence(timeout: 60))
        app.navigationBars["Status"].buttons.firstMatch.tap()
        XCTAssertTrue(app.firstScreen("Settings").waitForExistence(timeout: 5))

        verifyDoItRunsAtOnce()
        try verifyTheFinalMessageAndClose(fixture)
        verifyARefusalAndDismiss()
        try verifyAPressWaitsForTheComputer(fixture)
    }

    /// "Do it" starts the run on the computer now, and the card says so with no button left to press.
    private func verifyDoItRunsAtOnce() {
        openCard("Send the pricing deck", in: "New")
        XCTAssertTrue(runButton.waitForExistence(timeout: 10))
        shot("suggestion-new")
        press(runButton)
        XCTAssertTrue(app.staticTexts[working].waitForExistence(timeout: 20), "the press was not sent at once")
        XCTAssertFalse(runButton.exists)
        XCTAssertFalse(app.buttons["suggestion-close"].exists)
        shot("suggestion-running")
    }

    /// The end of the run comes with a later sync. Its card shows the message, and closing it takes the buttons away.
    private func verifyTheFinalMessageAndClose(_ fixture: NWEndpoint.Port) throws {
        _ = try exchange("finish", with: fixture)
        startAgain()
        openCard("Send the pricing deck", in: "Done")
        XCTAssertTrue(app.staticTexts["The deck is in your drafts."].waitForExistence(timeout: 10))
        XCTAssertFalse(runButton.exists)
        XCTAssertTrue(app.buttons["suggestion-dismiss"].exists)
        shot("suggestion-done")
        let close = app.buttons["suggestion-close"]
        press(close)
        XCTAssertTrue(close.waitForNonExistence(timeout: 20), "the close was not sent at once")
        XCTAssertTrue(app.staticTexts["The deck is in your drafts."].exists)
        back()
    }

    /// The computer's refusal shows in words and the buttons work again; a dismissed suggestion leaves the phone.
    private func verifyARefusalAndDismiss() {
        openCard("Tidy the old folder", in: "New", onThePage: true)
        press(runButton)
        let refusal = app.staticTexts["The computer has no folder to run it in."]
        XCTAssertTrue(refusal.waitForExistence(timeout: 20))
        XCTAssertTrue(runButton.isEnabled)
        shot("suggestion-refused")
        // The whole width of a button takes the tap, not only its word: Dismiss has no fill and no edge.
        let dismiss = app.buttons["suggestion-dismiss"]
        XCTAssertGreaterThanOrEqual(dismiss.frame.height, 44)
        for _ in 0..<3 where !dismiss.isHittable { app.swipeUp() }
        dismiss.coordinate(withNormalizedOffset: CGVector(dx: 0.05, dy: 0.5)).tap()
        XCTAssertTrue(app.staticTexts["suggestion-card"].waitForNonExistence(timeout: 20))
        XCTAssertFalse(row("Tidy the old folder").exists)
    }

    /// A press while the computer is off waits on the card, also over a new start of the app, and goes when it is back.
    private func verifyAPressWaitsForTheComputer(_ fixture: NWEndpoint.Port) throws {
        _ = try exchange("stop", with: fixture)
        openCard("Write the release notes", in: "New", onThePage: true)
        press(runButton)
        verifyTheCardWaits()
        shot("suggestion-waiting")
        app.terminate()
        app.launch()
        openCard("Write the release notes", in: "New")
        verifyTheCardWaits()
        _ = try exchange("restart", with: fixture)
        app.buttons["Try again"].tap()
        XCTAssertTrue(app.staticTexts[working].waitForExistence(timeout: 30), "the press did not go")
        XCTAssertFalse(waiting.exists)
    }

    private var waiting: XCUIElement {
        app.descendants(matching: .any)["suggestion-waiting"].firstMatch
    }

    /// The card says what waits and that the computer is off, and no button takes a second press.
    private func verifyTheCardWaits() {
        XCTAssertTrue(waiting.waitForExistence(timeout: 10))
        XCTAssertTrue(text(startingWith: "The computer is not reachable").waitForExistence(timeout: 30))
        XCTAssertTrue(waiting.exists)
        XCTAssertFalse(runButton.isEnabled)
        XCTAssertFalse(app.buttons["suggestion-dismiss"].isEnabled)
    }

    /// Starts the app again, and returns when the sync of the start is done.
    private func startAgain() {
        app.terminate()
        app.launch()
        let synced = app.staticTexts["Up to date. Synced just now."]
        XCTAssertTrue(synced.waitForExistence(timeout: 30))
        XCTAssertTrue(synced.waitForNonExistence(timeout: 10))
    }

    private func row(_ title: String) -> XCUIElement {
        app.buttons.matching(
            NSPredicate(format: "identifier BEGINSWITH 'suggestion-row-' AND label CONTAINS %@", title)
        ).firstMatch
    }

    private func openCard(_ title: String, in group: String, onThePage: Bool = false) {
        if !onThePage {
            app.tabBars.buttons["Chat"].tap()
            let lightbulb = app.buttons["suggestions-button"]
            XCTAssertTrue(lightbulb.waitForExistence(timeout: 20))
            lightbulb.tap()
        }
        let chip = app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", group)).firstMatch
        XCTAssertTrue(chip.waitForExistence(timeout: 10), group)
        chip.tap()
        XCTAssertTrue(row(title).waitForExistence(timeout: 10), "\(title) is not in \(group)")
        row(title).tap()
        XCTAssertTrue(app.staticTexts["suggestion-card"].waitForExistence(timeout: 10))
    }

    /// The button of the option Construct runs: each of the three suggestions has one.
    private var runButton: XCUIElement {
        app.buttons.matching(NSPredicate(format: "identifier BEGINSWITH 'suggestion-run-'")).firstMatch
    }

    private func press(_ button: XCUIElement) {
        XCTAssertTrue(button.waitForExistence(timeout: 10))
        for _ in 0..<3 where !button.isHittable { app.swipeUp() }
        button.tap()
    }

    private func back() {
        app.navigationBars.buttons.firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Suggestions"].waitForExistence(timeout: 5))
    }
}
