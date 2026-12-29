@testable import Construct
import ConstructShared
import SwiftUI
import XCTest

/// Typing on the Model page, with the page on a real window and its real text fields.
@MainActor
final class SettingsModelPageTests: XCTestCase {
    private let suite = "construct.model.page.test.\(UUID().uuidString)"
    private var window: UIWindow?

    override func tearDown() {
        window?.isHidden = true
        window = nil
        UserDefaults().removePersistentDomain(forName: suite)
    }

    /// A letter typed before the page has drawn the one before it stays: the field shows what was typed, not the
    /// state the page drew last.
    func testEveryLetterTypedFastStaysInEachField() async throws {
        let store = IosModelSettingsKt.iosModelSettingsStore(defaults: UserDefaults(suiteName: suite)!, service: suite)
        let model = SettingsModel(settings: store, onCommit: {})
        while model.state.value.loading { try await Task.sleep(nanoseconds: 20_000_000) }
        let fields = try await show(SettingsModelPage(state: model.state, actions: model.actions))
        XCTAssertEqual(fields.count, 3)

        let texts = ["http://127.0.0.1:8080/v1", "demo-model-1", "sk-fake-0123456789-do-not-use"]
        for (field, text) in zip(fields, texts) {
            field.becomeFirstResponder()
            for letter in text {
                field.insertText(String(letter))
                await Task.yield()
            }
            try await Task.sleep(nanoseconds: 300_000_000)
            XCTAssertEqual(field.text, text)
        }

        let held = model.state.value
        XCTAssertEqual([held.address, held.model, held.keyEntry], texts)
    }

    /// The text fields of `page` on a window, from the top one down.
    private func show(_ page: some View) async throws -> [UITextField] {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIHostingController(rootView: page)
        window.makeKeyAndVisible()
        self.window = window
        try await Task.sleep(nanoseconds: 500_000_000)
        return textFields(in: window).sorted {
            $0.convert($0.bounds, to: window).minY < $1.convert($1.bounds, to: window).minY
        }
    }

    private func textFields(in view: UIView) -> [UITextField] {
        ((view as? UITextField).map { [$0] } ?? []) + view.subviews.flatMap(textFields)
    }
}
