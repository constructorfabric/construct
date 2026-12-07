import XCTest

/// What the tests of the model setup and of the chat share: the app on its sample copy, a model provider on a local
/// port that answers as a real one would, and the steps and the screenshots both kinds of test use.
class ModelChatTestCase: XCTestCase {
    let app = XCUIApplication()
    let key = "sk-fake-ui-0123456789-do-not-use"
    let model = "demo-model-1"
    let saved = "A key is saved. Leave this empty to keep it."
    let keyNote = "Chats on the phone use your own API key. "
        + "They are billed to it, apart from any subscription you have."
    let noModel = "No model is set yet. Set one in Settings to chat."
    var provider: LocalModelProvider?
    var capture: Bool { ProcessInfo.processInfo.environment["CAPTURE_MOBILE_STATES"] == "1" }

    override func setUp() {
        continueAfterFailure = false
        app.launchEnvironment["CONSTRUCT_UI_TEST_ID"] = UUID().uuidString
    }

    override func tearDown() {
        provider?.close()
    }

    func serve(_ replies: [LocalModelProvider.Reply]) throws -> String {
        let ready = expectation(description: "local model provider started")
        var port: UInt16 = 0
        provider = try LocalModelProvider(key: key, model: model, replies: replies) {
            port = $0
            ready.fulfill()
        }
        wait(for: [ready], timeout: 5)
        return "http://127.0.0.1:\(port)/v1"
    }

    /// The Settings tab, and its Model page, where the form is: a row of the Settings list opens it.
    func settingsTab() {
        app.tabBars.buttons["Settings"].tap()
        openModel()
    }

    func openModel() {
        let row = app.descendants(matching: .any)["open-model"].firstMatch
        if !row.waitForExistence(timeout: 3) { app.tabBars.buttons["Settings"].tap() }
        XCTAssertTrue(row.waitForExistence(timeout: 10), "no Model row on the Settings page")
        row.tap()
        assertText("Model")
    }

    func setUpModel(address: String, keyValue: String? = nil) {
        fillModel(address: address, keyValue: keyValue)
        app.buttons["Save"].tap()
        assertText("Saved.")
        assertText(saved)
    }

    func fillModel(address: String, keyValue: String? = nil) {
        replace(app.textFields["Address"], with: address)
        replace(app.textFields["Model name"], with: model)
        replace(app.secureTextFields["API key"], with: keyValue ?? key)
    }

    /// The button of the bar that starts a chat: the first screen of the Chat page has it, and so has the history.
    func newChat() {
        app.navigationBars.buttons["New chat"].tap()
        assertNewChat()
    }

    /// A new chat shows the greeting for the time of the day above its message box.
    func assertNewChat() {
        XCTAssertTrue(app.staticTexts["chat-greeting"].waitForExistence(timeout: 15), "no greeting of a new chat")
    }

    /// The list of chats is one step below the chat: the history button at the start of the bar opens it, and the
    /// button before the Chat title of the bar goes back to the chat.
    func openHistory() {
        app.navigationBars.buttons["Chat history"].tap()
        XCTAssertTrue(app.navigationBars.buttons["Chat"].waitForExistence(timeout: 10), "the history did not open")
    }

    func send(_ text: String) {
        let composer = app.textFields["Ask Construct…"]
        XCTAssertTrue(composer.waitForExistence(timeout: 10))
        XCTAssertTrue(composer.isEnabled, "The message box is off before the message is typed.")
        composer.tap()
        composer.typeText(text)
        app.buttons["Send"].tap()
    }

    func chat(_ title: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", title)).firstMatch
    }

    /// The row of a chat that begins like `title` and is marked with `origin` ("Desktop", "Continued", "This phone").
    func chat(_ title: String, from origin: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@ AND label CONTAINS %@", title, origin)).firstMatch
    }

    func assertText(
        _ text: String,
        timeout: TimeInterval = 15,
        file: StaticString = #filePath,
        line: UInt = #line
    ) {
        XCTAssertTrue(app.staticTexts[text].waitForExistence(timeout: timeout), text, file: file, line: line)
    }

    func shot(_ name: String) {
        guard capture else { return }
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    /// The screen as it is now in the light appearance and in the dark one, as `<name>-light` and `<name>-dark`.
    func shotInBothAppearances(_ name: String, file: StaticString = #filePath, line: UInt = #line) {
        guard capture else { return }
        let device = XCUIDevice.shared
        let before = device.appearance
        device.appearance = .light
        Thread.sleep(forTimeInterval: 1.5)
        let light = pageBrightness()
        XCTAssertGreaterThan(light, 0.4, "The screen is not in the light appearance.", file: file, line: line)
        shot("\(name)-light")

        device.appearance = .dark
        // The screen takes a moment to change, and a picture taken at once would be of the light appearance.
        let deadline = Date().addingTimeInterval(10)
        while pageBrightness() > light / 2 && Date() < deadline {
            Thread.sleep(forTimeInterval: 0.5)
        }
        Thread.sleep(forTimeInterval: 1)
        let dark = pageBrightness()
        XCTAssertLessThan(dark, light / 2, "The screen is not in the dark appearance.", file: file, line: line)
        shot("\(name)-dark")
        device.appearance = before
    }

    /// How light the page is at the left edge of the screen, where there is only its background (dimmed behind an
    /// alert): 0 is black and 1 is white.
    private func pageBrightness() -> Double {
        guard let image = XCUIScreen.main.screenshot().image.cgImage,
            let data = image.dataProvider?.data,
            let bytes = CFDataGetBytePtr(data)
        else { return 1 }
        let bytesPerPixel = image.bitsPerPixel / 8
        let offset = (image.height * 45 / 100) * image.bytesPerRow + 4 * bytesPerPixel
        guard offset + 2 < CFDataGetLength(data) else { return 1 }
        // The bytes belong to `data`, which must stay alive while they are read.
        return withExtendedLifetime(data) {
            let channels = (0..<3).map { Double(bytes[offset + $0]) }
            return channels.reduce(0, +) / (3 * 255)
        }
    }

    func replace(_ field: XCUIElement, with text: String) {
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        let end = field.coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.5))
        end.tap()
        for _ in 0..<3 {
            guard let value = field.value as? String, !value.isEmpty, value != field.placeholderValue else { break }
            field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: value.count))
            if let remaining = field.value as? String, !remaining.isEmpty, remaining != field.placeholderValue {
                end.tap()
            }
        }
        let value = field.value as? String
        XCTAssertTrue(value == "" || value == field.placeholderValue)
        field.typeText(text)
        let done = app.keyboards.buttons["Done"]
        if done.exists { done.tap() }
    }
}
