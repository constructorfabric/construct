import Network
import XCTest

/// The buttons and the field of a suggestion's card against the computer's test program, which has five suggestions. It
/// runs the first and the third, refuses to run the second, has no action for the fourth, which takes the person's
/// words, and adds the last as the person's item. The app checks the computer by itself only every ten minutes in this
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
        try verifyTheStepsShowAsTheRunGoes(fixture)
        try verifyAReplyGoesOnWithTheRun(fixture)
        try verifyTheFinalMessageAndClose(fixture)
        verifyARefusalAndDismiss()
        try verifyAnItemIsAddedToMemory(fixture)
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
        XCTAssertTrue(app.staticTexts["Starting up…"].waitForExistence(timeout: 10))
        shot("suggestion-starting")
    }

    /// What the run does shows on the open card by itself, the last steps first and the others when asked.
    private func verifyTheStepsShowAsTheRunGoes(_ fixture: NWEndpoint.Port) throws {
        _ = try exchange("work", with: fixture)
        XCTAssertTrue(app.staticTexts["Writing decks/pricing.md"].waitForExistence(timeout: 10), "no step came")
        XCTAssertFalse(app.staticTexts["Starting up…"].exists)
        let first = app.staticTexts["I will look at the last deck first."]
        XCTAssertFalse(first.exists)
        shot("suggestion-running")
        app.buttons["Show earlier steps (1 more)"].tap()
        XCTAssertTrue(first.waitForExistence(timeout: 5))
        app.buttons["Show less"].tap()
        XCTAssertTrue(first.waitForNonExistence(timeout: 5))
    }

    /// The end of the run shows on the open card by itself. It takes a reply: the words go to the computer at once, and
    /// the run goes on.
    private func verifyAReplyGoesOnWithTheRun(_ fixture: NWEndpoint.Port) throws {
        _ = try exchange("finish", with: fixture)
        let message = app.staticTexts["The deck is in your drafts."]
        XCTAssertTrue(message.waitForExistence(timeout: 15), "the end of the run did not come by itself")
        XCTAssertFalse(app.staticTexts["What Construct is doing"].exists)
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        XCTAssertEqual(field.label, "Tell Construct what to change")
        XCTAssertFalse(app.buttons["suggestion-send"].isEnabled)
        write("Add the March prices", shot: "suggestion-reply")
        press(app.buttons["suggestion-send"])
        XCTAssertTrue(app.staticTexts[working].waitForExistence(timeout: 20), "the reply was not sent at once")
        XCTAssertFalse(field.exists)
        XCTAssertTrue(app.staticTexts["You asked for changes"].waitForExistence(timeout: 10))
        XCTAssertFalse(message.exists, "the last run's message is not what this one does")
        shot("suggestion-reply-running")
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
        // Rounded: the height is counted from where the button is on the screen, and 44 can come as 43.99999999999994.
        XCTAssertGreaterThanOrEqual(dismiss.frame.height.rounded(), 44)
        for _ in 0..<3 where !dismiss.isHittable { app.swipeUp() }
        dismiss.coordinate(withNormalizedOffset: CGVector(dx: 0.05, dy: 0.5)).tap()
        XCTAssertTrue(app.staticTexts["suggestion-card"].waitForNonExistence(timeout: 20))
        XCTAssertFalse(row("Tidy the old folder").exists)
    }

    /// The computer takes a while to add an item: the card waits and shows by itself how it ended, first that Memory
    /// did not keep it, and after another press that it is done.
    private func verifyAnItemIsAddedToMemory(_ fixture: NWEndpoint.Port) throws {
        openCard("Book the review room", in: "New", onThePage: true)
        XCTAssertEqual(runButton.label, "Add as my item")
        shot("suggestion-add")
        press(runButton)
        verifyTheItemIsBeingAdded()
        shot("suggestion-adding")
        _ = try exchange("lose", with: fixture)
        let refusal = app.staticTexts["Construct could not add it to your Memory. Try again."]
        XCTAssertTrue(refusal.waitForExistence(timeout: 20), "the refusal did not come by itself")
        XCTAssertFalse(waiting.exists)
        XCTAssertTrue(runButton.isEnabled)
        shot("suggestion-not-kept")

        press(runButton)
        verifyTheItemIsBeingAdded()
        XCTAssertFalse(refusal.exists)
        _ = try exchange("keep", with: fixture)
        XCTAssertTrue(waiting.waitForNonExistence(timeout: 20), "the end did not come by itself")
        XCTAssertFalse(refusal.exists)
        XCTAssertFalse(runButton.exists)
        shot("suggestion-added")
        back()
        let done = app.buttons.matching(NSPredicate(format: "label BEGINSWITH 'Done'")).firstMatch
        done.tap()
        XCTAssertTrue(row("Book the review room").waitForExistence(timeout: 10))
    }

    private func verifyTheItemIsBeingAdded() {
        XCTAssertTrue(waiting.waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["The computer adds it to your Memory. This can take up to a minute."].exists)
        XCTAssertFalse(runButton.isEnabled)
    }

    /// A press while the computer is off waits on the card, also over a new start of the app, and goes when it is back.
    private func verifyAPressWaitsForTheComputer(_ fixture: NWEndpoint.Port) throws {
        _ = try exchange("stop", with: fixture)
        openCard("Write the release notes", in: "New", onThePage: true)
        press(runButton)
        verifyTheCardWaits()
        shot("suggestion-waiting")
        back()
        openCard("Thank the reviewers", in: "New", onThePage: true)
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        XCTAssertEqual(field.label, "Tell Construct what to do")
        write("Name everyone who helped", shot: "suggestion-instruct")
        press(app.buttons["suggestion-send"])
        XCTAssertTrue(waiting.waitForExistence(timeout: 10))
        XCTAssertTrue(app.staticTexts["Name everyone who helped"].exists)
        XCTAssertFalse(field.exists)
        shot("suggestion-instruct-waiting")
        app.terminate()
        app.launch()
        openCard("Write the release notes", in: "New")
        verifyTheCardWaits()
        _ = try exchange("restart", with: fixture)
        app.buttons["Try again"].tap()
        XCTAssertTrue(app.staticTexts[working].waitForExistence(timeout: 30), "the press did not go")
        XCTAssertFalse(waiting.exists)
        back()
        openCard("Thank the reviewers", in: "In progress", onThePage: true)
        XCTAssertTrue(app.staticTexts[working].waitForExistence(timeout: 10), "the words did not go")
        XCTAssertFalse(waiting.exists)
    }

    /// The field for the person's words. A field that grows with its text is a text view to some versions of iOS.
    private var field: XCUIElement {
        app.descendants(matching: .any)["suggestion-words"].firstMatch
    }

    private func write(_ text: String, shot name: String) {
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        for _ in 0..<3 where !field.isHittable { app.swipeUp() }
        field.tap()
        field.typeText(text)
        XCTAssertTrue(app.buttons["suggestion-send"].isEnabled)
        XCTAssertTrue(app.buttons["suggestion-send"].isHittable, "Send is under the keyboard")
        shot(name)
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
