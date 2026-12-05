import XCTest

/// A chat of the computer, and one the computer forked, are written in and deleted on the phone like any other, and the
/// note about the key shows before the first chat of the phone. A fork is a chat the phone wrote in, so with one in the
/// list the key has been used. The app runs on its sample copy with one more chat of the computer, and its fork when
/// the test asks, with the ids of a sync (the chat core takes only those).
final class ChatContinueTests: ModelChatTestCase {
    private let continuedNote = "This chat was continued on the phone. "
        + "The computer had newer messages in the original, so this is a separate chat."
    private let removedFromBoth = "This removes the conversation and its messages "
        + "from the phone and, at the next sync, from the computer."

    func testComputerChatCanBeWrittenInAndDeleted() throws {
        app.launchEnvironment["CONSTRUCT_UI_TEST_CONTINUABLE_CHATS"] = "computer"
        let address = try serve([
            .stream("The shoes go in the side pocket.", pause: 0),
            .stream("Phone chat answer.", pause: 0)
        ])
        app.launch()
        let computerChat = chat("Pack for the trip", from: "Desktop")
        XCTAssertTrue(computerChat.waitForExistence(timeout: 10))
        settingsTab()
        setUpModel(address: address)
        app.tabBars.buttons["Chat"].tap()

        computerChat.tap()
        assertText("Start with the passport and the charger.")
        XCTAssertFalse(app.staticTexts["This chat was started on a computer and is read-only."].exists)
        assertText(keyNote)
        XCTAssertTrue(app.buttons["Conversation actions"].exists)
        shotInBothAppearances("chat-computer-thread")
        send("And the shoes?")
        assertText("The shoes go in the side pocket.")
        assertText("And the shoes?")
        XCTAssertTrue(app.buttons["Stop"].waitForNonExistence(timeout: 10))

        app.buttons["Conversation actions"].tap()
        app.buttons["Delete"].tap()
        XCTAssertTrue(app.alerts.staticTexts[removedFromBoth].waitForExistence(timeout: 5))
        shotInBothAppearances("chat-computer-delete")
        app.alerts.buttons["Delete"].tap()
        XCTAssertTrue(chat("Pack for the trip", from: "Desktop").waitForNonExistence(timeout: 10))

        // The note shows before the first chat of the phone, and only then.
        newChat()
        assertText(keyNote)
        shotInBothAppearances("chat-new-key-note")
        send("A chat of the phone")
        assertText("Phone chat answer.")
        XCTAssertTrue(app.buttons["Stop"].waitForNonExistence(timeout: 10))
        app.navigationBars.buttons["Chat"].tap()
        newChat()
        XCTAssertFalse(app.staticTexts[keyNote].exists)
        // The chat is a page above the tabs, so the tab bar is back only in the list.
        app.navigationBars.buttons["Chat"].tap()
        settingsTab()
        app.buttons["Remove key"].tap()
        XCTAssertTrue(app.buttons["Remove key"].waitForNonExistence(timeout: 10))
    }

    func testContinuedChatSaysSoAndCanBeWrittenInAndDeleted() throws {
        app.launchEnvironment["CONSTRUCT_UI_TEST_CONTINUABLE_CHATS"] = "fork"
        let address = try serve([.stream("The jacket goes on top.", pause: 0)])
        app.launch()
        let fork = chat("Pack for the trip", from: "Continued")
        XCTAssertTrue(fork.waitForExistence(timeout: 10))
        XCTAssertTrue(chat("Pack for the trip", from: "Desktop").exists)
        shotInBothAppearances("chat-list-continued")
        settingsTab()
        setUpModel(address: address)
        app.tabBars.buttons["Chat"].tap()

        fork.tap()
        assertText(continuedNote)
        assertText("Add the rain jacket")
        XCTAssertFalse(app.staticTexts[keyNote].exists)
        shotInBothAppearances("chat-continued")
        send("Where does it go?")
        assertText("The jacket goes on top.")
        XCTAssertTrue(app.buttons["Stop"].waitForNonExistence(timeout: 10))

        app.buttons["Conversation actions"].tap()
        app.buttons["Delete"].tap()
        XCTAssertTrue(app.alerts.staticTexts[removedFromBoth].waitForExistence(timeout: 5))
        app.alerts.buttons["Delete"].tap()
        XCTAssertTrue(chat("Pack for the trip", from: "Desktop").waitForExistence(timeout: 10))
        XCTAssertTrue(chat("Pack for the trip", from: "Continued").waitForNonExistence(timeout: 10))
        settingsTab()
        app.buttons["Remove key"].tap()
        XCTAssertTrue(app.buttons["Remove key"].waitForNonExistence(timeout: 10))
    }
}
