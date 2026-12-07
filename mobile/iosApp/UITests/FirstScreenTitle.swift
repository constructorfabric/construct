import XCTest

extension XCUIApplication {
    /// The title of the first screen of a page. A page with no bar keeps its title as a heading for VoiceOver, with
    /// the identifier `page-title-<title>`; the Chat page has actions, so its title names its bar.
    func firstScreen(_ title: String) -> XCUIElement {
        title == "Chat" ? navigationBars[title] : descendants(matching: .any)["page-title-\(title)"].firstMatch
    }
}
