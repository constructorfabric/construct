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
            .stream((1...40).map { "- Thing \($0)" }.joined(separator: "\n"), pause: 0),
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
        try readFurtherUpWhileTheComputerGoesOn(fixture)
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
        // The chat is open all the while: the line comes to it with the next sync.
        assertText("Add an umbrella: it rains there in May.", timeout: 30)
        assertText("Socks, shirts and a jacket.")
        shot("chat-sync-phone")
    }

    /// A person who reads further up in the open chat stays there when a line of the computer comes to its end.
    private func readFurtherUpWhileTheComputerGoesOn(_ fixture: NWEndpoint.Port) throws {
        let question = "Make it a long list"
        send(question)
        XCTAssertTrue(element(startingWith: "Thing 1").waitForExistence(timeout: 15), "no answer")
        let asked = app.staticTexts[question]
        for _ in 0..<4 { app.scrollViews.firstMatch.swipeUp() }
        XCTAssertFalse(inSight(asked, app), "the page is not at the end")
        for _ in 0..<6 where !inSight(asked, app) { app.scrollViews.firstMatch.swipeDown() }
        XCTAssertTrue(inSight(asked, app), "the question is not in reach")
        let place = placeAtRest(of: asked)
        _ = try exchange("read", with: fixture)
        let moved = expectation(for: NSPredicate { [asked] _, _ in
            !asked.exists || abs(asked.frame.minY - place) > 1
        }, evaluatedWith: nil)
        moved.isInverted = true
        wait(for: [moved], timeout: 12)
        let added = app.staticTexts["And a towel."]
        for _ in 0..<8 where !inSight(added, app) { app.scrollViews.firstMatch.swipeUp() }
        XCTAssertTrue(inSight(added, app), "the line of the computer is not at the end")
    }

    /// Where the element is once the page has come to rest after a swipe.
    private func placeAtRest(of element: XCUIElement) -> CGFloat {
        var place = element.frame.minY
        for _ in 0..<20 {
            Thread.sleep(forTimeInterval: 0.3)
            let now = element.frame.minY
            if now == place { break }
            place = now
        }
        return place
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
        // The rows move up when this notice goes, and a tap at that moment opens the chat below.
        XCTAssertTrue(app.staticTexts["Up to date. Synced just now."].waitForNonExistence(timeout: 10))
        row.tap()
    }
}

/// Whether the middle of the element is between the bar at the top and the field at the bottom. A row out of the page
/// has no hit point to ask for.
private func inSight(_ element: XCUIElement, _ app: XCUIApplication) -> Bool {
    guard element.exists else { return false }
    let page = app.scrollViews.firstMatch.frame.insetBy(dx: 0, dy: 60)
    return page.contains(CGPoint(x: page.midX, y: element.frame.midY))
}
