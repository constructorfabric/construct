import Network
import XCTest

/// The chats between the phone and the computer's test program, which has one chat. The person goes on in it on the
/// phone, starts one of their own, and deletes one; the computer goes on in the phone's chat, and once both write in
/// the same chat while the computer is off. The script looks in the program's file for what the computer holds, and the
/// app checks the computer every few seconds.
final class ChatSyncTests: ModelChatTestCase {
    private let trip = "Pack for the trip"
    private let list = "Write a packing list"

    func testChatsGoBothWays() throws {
        let fixture = try fixturePort()
        app.launchArguments.append("--sync-test")
        app.launchEnvironment["CONSTRUCT_UI_TEST_EMPTY_COPY"] = "1"
        let address = try serve([
            .stream("The shoes go in the side pocket.", pause: 0),
            .stream("Socks, shirts and a jacket.", pause: 0),
            .stream("The hat goes on top.", pause: 0)
        ])
        app.launch()
        openComputer()
        try startPairing(fixture)
        XCTAssertTrue(app.staticTexts["Paired computer"].waitForExistence(timeout: 60))
        XCTAssertTrue(app.staticTexts["Copying from your computer"].waitForNonExistence(timeout: 60))
        app.navigationBars["Status"].buttons.firstMatch.tap()
        settingsTab()
        setUpModel(address: address)
        app.tabBars.buttons["Chat"].tap()

        try goOnInAChatOfTheComputer(fixture)
        try startAChatTheComputerGoesOnIn(fixture)
        try writeInAChatTheComputerWritesInToo(fixture)
        try deleteAChatOfTheComputer(fixture)
    }

    private func goOnInAChatOfTheComputer(_ fixture: NWEndpoint.Port) throws {
        open(trip, from: "Desktop")
        assertText("Start with the passport and the charger.")
        send("And the shoes?")
        assertText("The shoes go in the side pocket.")
        _ = try exchange("turns", with: fixture)
        shot("chat-sync-computer")
    }

    /// What the computer adds to a chat of the phone shows in it, after the phone's own lines.
    private func startAChatTheComputerGoesOnIn(_ fixture: NWEndpoint.Port) throws {
        openHistory()
        newChat()
        send(list)
        assertText("Socks, shirts and a jacket.")
        _ = try exchange("started", with: fixture)
        openHistory()
        // The list follows the sync, and a chat shows what it held when it was opened.
        let added = NSPredicate(format: "label CONTAINS %@", "Add an umbrella")
        XCTAssertTrue(app.buttons.matching(added).firstMatch.waitForExistence(timeout: 30), "no line of the computer")
        open(list, from: "This phone", inTheList: true)
        assertText("Socks, shirts and a jacket.")
        assertText("Add an umbrella: it rains there in May.")
        shot("chat-sync-phone")
    }

    /// Neither side loses a line: the phone's go to a chat of their own, a fork, and the computer's chat stays.
    private func writeInAChatTheComputerWritesInToo(_ fixture: NWEndpoint.Port) throws {
        _ = try exchange("stop", with: fixture)
        openHistory()
        open(trip, from: "Desktop", inTheList: true)
        send("And the hat?")
        assertText("The hat goes on top.")
        _ = try exchange("both", with: fixture)
        openHistory()
        XCTAssertTrue(chat(trip, from: "Continued").waitForExistence(timeout: 60), "no chat was forked")
        XCTAssertTrue(chat(trip, from: "Desktop").exists)
        shot("chat-sync-list")
        open(trip, from: "Desktop", inTheList: true)
        assertText("The tickets are in the blue folder.")
        XCTAssertFalse(app.staticTexts["And the hat?"].exists)
        openHistory()
        open(trip, from: "Continued", inTheList: true)
        assertText("The hat goes on top.")
        XCTAssertFalse(app.staticTexts["The tickets are in the blue folder."].exists)
        shot("chat-sync-fork")
    }

    private func deleteAChatOfTheComputer(_ fixture: NWEndpoint.Port) throws {
        openHistory()
        open(trip, from: "Desktop", inTheList: true)
        app.buttons["Conversation actions"].tap()
        app.buttons["Delete"].tap()
        XCTAssertTrue(app.alerts.buttons["Delete"].waitForExistence(timeout: 5))
        app.alerts.buttons["Delete"].tap()
        assertNewChat()
        _ = try exchange("deleted", with: fixture)
        openHistory()
        XCTAssertTrue(chat(trip, from: "Continued").waitForExistence(timeout: 10))
        XCTAssertFalse(chat(trip, from: "Desktop").exists)
        shot("chat-sync-deleted")
    }

    private func open(_ title: String, from origin: String, inTheList: Bool = false) {
        if !inTheList { openHistory() }
        let row = chat(title, from: origin)
        XCTAssertTrue(row.waitForExistence(timeout: 20), "no chat \(title) from \(origin)")
        row.tap()
    }
}
