import XCTest

final class ModelAndChatTests: ModelChatTestCase {
    func testModelSetupSavesTestsAndRemovesTheKey() throws {
        let address = try serve([
            .json(200, #"{"choices":[{"message":{"content":"pong"}}]}"#, pause: capture ? 4 : 0),
            .json(200, Self.toolCall),
            .json(200, #"{"choices":[{"message":{"content":"The sum is 5."}}]}"#)
        ])
        app.launch()
        settingsTab()
        assertText(keyNote)
        shotInBothAppearances("settings-key-note")
        shot("settings-nomodel")

        XCTAssertFalse(app.buttons["Test"].isEnabled)
        app.buttons["Save"].tap()
        assertText("This field is required")
        shot("settings-fielderror")
        setUpModel(address: address)
        shot("settings-saved")

        app.terminate()
        app.launch()
        settingsTab()
        assertText(saved)
        XCTAssertEqual(app.textFields["Address"].value as? String, address)
        XCTAssertEqual(app.textFields["Model name"].value as? String, model)
        XCTAssertFalse(app.staticTexts[key].exists)
        shot("settings-ready")
        app.buttons["Test"].tap()
        if capture {
            assertText("Answers: checking")
            shot("settings-testrunning")
        }
        assertText("Answers: works")
        assertText("Uses tools: works")
        shot("settings-testpassed")

        replace(app.textFields["Model name"], with: "missing-model")
        app.buttons["Test"].tap()
        assertText("Answers: the provider has no model with this name.")
        assertText("Uses tools: skipped")
        shot("settings-testfailed")

        app.buttons["Remove key"].tap()
        XCTAssertTrue(app.buttons["Remove key"].waitForNonExistence(timeout: 10))
        XCTAssertFalse(app.staticTexts[saved].exists)
        XCTAssertEqual(app.textFields["Address"].value as? String, address)
    }

    func testPhoneChatStreamsStopsRetriesAndDeletes() throws {
        let address = try serve([
            .stream("A partial answer."),
            .stream("A complete answer.", pause: 1),
            .stream("Another answer.", pause: 0)
        ])
        app.launch()
        XCTAssertTrue(chat("Plan my week").waitForExistence(timeout: 10))
        newChat()
        assertText("No model is set yet. Set one in Settings to chat.")
        shot("chat-nomodel")

        app.buttons["Open Settings"].tap()
        openModel()
        setUpModel(address: address)
        app.tabBars.buttons["Chat"].tap()
        assertText("Model: \(model)")
        shot("chat-new")
        send("Stop this answer")
        assertText("A partial answer.")
        XCTAssertNotEqual(app.textFields["Message Construct"].value as? String, "Stop this answer")
        shot("chat-answering")
        app.buttons["Stop"].tap()
        assertText("Stopped. The part that was written is kept.")
        assertText("A partial answer.")
        shot("chat-stopped")

        app.buttons["Try again"].tap()
        assertText("A complete answer.")
        XCTAssertTrue(app.buttons["Stop"].waitForNonExistence(timeout: 10))
        shot("chat-thread")
        app.buttons["Conversation actions"].tap()
        app.buttons["Delete"].tap()
        app.alerts.buttons["Delete"].tap()
        XCTAssertTrue(chat("Plan my week").waitForExistence(timeout: 10))
        XCTAssertFalse(chat("Stop this answer").exists)

        newChat()
        send("Delete this too")
        assertText("Another answer.")
        XCTAssertTrue(app.buttons["Stop"].waitForNonExistence(timeout: 10))
        app.navigationBars.buttons["Chat"].tap()
        assertCompactList(newest: "Delete this too")
        shot("chat-list")
        app.buttons["Chat actions"].tap()
        app.buttons["Delete all"].tap()
        XCTAssertTrue(app.alerts["Delete all conversations?"].waitForExistence(timeout: 5))
        shot("chat-confirm")
        app.alerts.buttons["Yes, delete all"].tap()
        XCTAssertTrue(chat("Delete this too").waitForNonExistence(timeout: 10))
        XCTAssertTrue(chat("Plan my week").exists)
        settingsTab()
        app.buttons["Remove key"].tap()
        XCTAssertTrue(app.buttons["Remove key"].waitForNonExistence(timeout: 10))
    }

    func testChatShowsProviderReasons() throws {
        let address = try serve([])
        app.launch()
        XCTAssertTrue(chat("What do you know about me?").waitForExistence(timeout: 10))

        settingsTab()
        setUpModel(address: address, keyValue: "wrong-fake-key")
        app.tabBars.buttons["Chat"].tap()
        newChat()
        send("Check the key")
        assertText("The provider did not accept the API key.", timeout: 40)
        shot("chat-failed")

        app.buttons["Open Settings"].tap()
        openModel()
        replace(app.textFields["Model name"], with: "missing-model")
        XCTAssertEqual(app.textFields["Model name"].value as? String, "missing-model")
        replace(app.secureTextFields["API key"], with: key)
        app.buttons["Save"].tap()
        assertText("Saved.")
        app.tabBars.buttons["Chat"].tap()
        assertText("Model: missing-model")
        app.buttons["Try again"].tap()
        assertText("The provider has no model with this name.", timeout: 40)
        XCTAssertEqual(app.scrollViews.staticTexts.matching(identifier: "Check the key").count, 1)
        shot("chat-model-not-found")
        app.buttons["Open Settings"].tap()
        openModel()
        app.buttons["Remove key"].tap()
        XCTAssertTrue(app.buttons["Remove key"].waitForNonExistence(timeout: 10))
    }

    func testEmptyCopyShowsTheNewChatAction() {
        app.launchEnvironment["CONSTRUCT_UI_TEST_EMPTY_COPY"] = "1"
        app.launch()
        assertText("No chats yet")
        assertText(keyNote)
        shotInBothAppearances("chat-empty-key-note")
        shot("chat-empty")
        app.buttons["new-chat-empty-state"].tap()
        assertText("What can I help with?")
    }

    func testUnreachableProviderOffersSettingsAndChatReflectsKeyRemoval() throws {
        let address = try serve([])
        provider?.close()
        provider = nil
        app.launch()
        settingsTab()
        fillModel(address: address)
        app.buttons["Save"].tap()
        app.tabBars.buttons["Chat"].tap()
        newChat()
        assertText("Model: \(model)")
        send("Check the address")
        assertText("Nothing answered at the model address.", timeout: 40)
        app.buttons["Open Settings"].tap()
        openModel()
        app.buttons["Remove key"].tap()
        app.tabBars.buttons["Chat"].tap()
        assertText("No model is set yet. Set one in Settings to chat.")
    }

    private func assertCompactList(newest title: String) {
        let phoneChat = chat(title)
        let desktopChat = chat("What do you know about me?")
        XCTAssertTrue(phoneChat.waitForExistence(timeout: 10))
        XCTAssertTrue(desktopChat.exists)
        XCTAssertTrue(phoneChat.label.contains("This phone"))
        XCTAssertTrue(desktopChat.label.contains("Desktop"))
        let rowSpacing = desktopChat.frame.minY - phoneChat.frame.minY
        XCTAssertGreaterThan(rowSpacing, 0)
        XCTAssertLessThan(rowSpacing, 80)
    }

    private static let toolCall = """
        {"choices":[{"message":{"content":null,"tool_calls":[{"id":"call_1","type":"function",
        "function":{"name":"add","arguments":"{\\"a\\":2,\\"b\\":3}"}}]}}]}
        """
}
