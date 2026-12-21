@testable import Construct
import ConstructShared
import SwiftUI
import XCTest

/// A shake of the phone opens the feedback sheet on a page that allows it, and not on the Glasshouse page.
@MainActor
final class FeedbackShakeTests: XCTestCase {
    private struct Quiet: FeedbackSender {
        func send(text: String, liked: Bool?, screenshot: Data?) async -> String? { nil }
    }

    /// The window with the page's host, once the content has appeared: the modifier subscribes to the shake before
    /// its content appears. `over` adds what a page puts over itself, a sheet or an alert.
    private func start(
        on page: Page,
        over: (AnyView) -> AnyView = { $0 }
    ) async throws -> (UIWindow, UIViewController) {
        var appeared = false
        let content = over(AnyView(Color.clear.onAppear { appeared = true }))
        let host = UIHostingController(rootView: content.feedbackOnShake(page: page) { Quiet() })
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
        window.rootViewController = host
        window.makeKeyAndVisible()
        try await wait { appeared }
        XCTAssertTrue(appeared, "The content did not appear, so the shake has no subscriber.")
        return (window, host)
    }

    /// What the person sees on top: the last controller of the chain presented over `controller`.
    private func top(of controller: UIViewController) -> UIViewController {
        var top = controller
        while let next = top.presentedViewController { top = next }
        return top
    }

    /// Waits until `condition` holds, for at most `seconds`.
    private func wait(_ seconds: Double = 5, until condition: () -> Bool) async throws {
        let end = Date().addingTimeInterval(seconds)
        while !condition() && Date() < end { try await Task.sleep(nanoseconds: 50_000_000) }
    }

    /// Lets what a wrong shake would do happen, so that its absence means something.
    private func settle() async throws { try await Task.sleep(nanoseconds: 700_000_000) }

    func testAShakeOpensTheSheetOnEveryPageButGlasshouse() async throws {
        for page in Page.allCases where page != .glasshouse {
            let (window, host) = try await start(on: page)
            window.motionEnded(.motionShake, with: nil)
            try await wait { host.presentedViewController != nil }
            XCTAssertNotNil(host.presentedViewController, "\(page)")
            window.isHidden = true
        }
    }

    func testAShakeDoesNotOpenTheSheetOnTheGlasshousePage() async throws {
        let (window, host) = try await start(on: .glasshouse)
        window.motionEnded(.motionShake, with: nil)
        try await settle()
        XCTAssertNil(host.presentedViewController)
        window.isHidden = true
    }

    func testSendFeedbackInSettingsOpensTheSheetAsAShakeWould() async throws {
        let (window, host) = try await start(on: .settings)
        NotificationCenter.default.post(name: .constructFeedbackAsked, object: window)
        try await wait { host.presentedViewController != nil }
        XCTAssertNotNil(host.presentedViewController)
        window.isHidden = true
    }

    func testAskingForFeedbackDoesNotOpenTheSheetOnTheGlasshousePage() async throws {
        let (window, host) = try await start(on: .glasshouse)
        NotificationCenter.default.post(name: .constructFeedbackAsked, object: window)
        try await settle()
        XCTAssertNil(host.presentedViewController)
        window.isHidden = true
    }

    func testAnotherMotionDoesNotOpenTheSheet() async throws {
        let (window, host) = try await start(on: .chat)
        window.motionEnded(.none, with: nil)
        try await settle()
        XCTAssertNil(host.presentedViewController)
        window.isHidden = true
    }

    func testASecondShakeKeepsTheSheetThatIsOpen() async throws {
        let (window, host) = try await start(on: .chat)
        window.motionEnded(.motionShake, with: nil)
        try await wait { host.presentedViewController != nil }
        let first = host.presentedViewController
        XCTAssertNotNil(first)
        window.motionEnded(.motionShake, with: nil)
        try await settle()
        XCTAssertTrue(top(of: host) === first)
        window.isHidden = true
    }

    func testAShakeDoesNotOpenTheSheetOverASheetOfThePage() async throws {
        let (window, host) = try await start(on: .chat)
        let other = UIViewController()
        host.present(other, animated: false)
        window.motionEnded(.motionShake, with: nil)
        try await settle()
        XCTAssertTrue(top(of: host) === other)
        window.isHidden = true
    }

    func testAShakeDoesNotOpenTheSheetOverASwiftUISheetOrAlertOfAPage() async throws {
        let covers: [(String, (AnyView) -> AnyView)] = [
            ("sheet", { AnyView($0.sheet(isPresented: .constant(true)) { Text("A page's sheet") }) }),
            ("alert", { AnyView($0.alert("A page's alert", isPresented: .constant(true)) { Button("OK") {} }) })
        ]
        for (name, over) in covers {
            let (window, host) = try await start(on: .chat, over: over)
            try await wait { host.presentedViewController != nil }
            let page = host.presentedViewController
            XCTAssertNotNil(page, name)
            window.motionEnded(.motionShake, with: nil)
            try await settle()
            XCTAssertTrue(top(of: host) === page, name)
            window.isHidden = true
        }
    }

    func testTheSheetCannotOpenOverAnotherOrWhereItIsNotAllowed() {
        XCTAssertFalse(FeedbackShake.opens(on: .chat, sheetOpen: true))
        XCTAssertFalse(FeedbackShake.opens(on: .glasshouse, sheetOpen: false))
        XCTAssertTrue(FeedbackShake.opens(on: .chat, sheetOpen: false))
    }
}

private struct Sent {
    let text: String
    let liked: Bool?
    let screenshot: Data?
}

/// What the sheet sends and when it can.
@MainActor
final class FeedbackDraftTests: XCTestCase {
    private final class Recorder: FeedbackSender, @unchecked Sendable {
        var sent: Sent?
        var reason: String?
        func send(text: String, liked: Bool?, screenshot: Data?) async -> String? {
            sent = Sent(text: text, liked: liked, screenshot: screenshot)
            return reason
        }
    }

    func testTheScreenshotReachesKotlinByteForByte() {
        let png = Data((0..<5_000).map { UInt8(truncatingIfNeeded: $0 &* 7) })
        let bytes = FeedbackIosKt.screenshotBytes(data: png)
        XCTAssertEqual(Int(bytes.size), png.count)
        XCTAssertEqual((0..<png.count).map { UInt8(bitPattern: bytes.get(index: Int32($0))) }, Array(png))
        XCTAssertEqual(FeedbackIosKt.screenshotBytes(data: Data()).size, 0)
    }

    func testNothingIsSentWithoutATextAndALikeIsNotEnough() {
        let model = FeedbackDraft(sender: Recorder(), screenshot: nil)
        XCTAssertFalse(model.canSend)
        model.text = "  \n "
        XCTAssertFalse(model.canSend)
        model.choose(false)
        XCTAssertFalse(model.canSend)
        model.text = "Too dim"
        XCTAssertTrue(model.canSend)
        model.choose(false)
        XCTAssertNil(model.liked)
    }

    func testTheReasonTheSheetShowsIsOneLineThePersonCanActOn() {
        XCTAssertEqual(SharedFeedbackSender.say("the text is empty"), "the text is empty")
        XCTAssertEqual(SharedFeedbackSender.say("413: too big\nmore"), "413: too big")
        let unreachable = SharedFeedbackSender.say("Exception in http request: Error Domain=NSURLErrorDomain")
        XCTAssertTrue(unreachable.hasSuffix("Check the connection and try again."))
    }

    func testTheScreenshotIsSentUntilItIsRemoved() async {
        let recorder = Recorder()
        let model = FeedbackDraft(sender: recorder, screenshot: Data([1, 2]))
        model.text = " Too dim "
        model.choose(true)
        await model.send()
        XCTAssertEqual(model.phase, .sent)
        XCTAssertEqual(recorder.sent?.text, "Too dim")
        XCTAssertEqual(recorder.sent?.liked, true)
        XCTAssertEqual(recorder.sent?.screenshot, Data([1, 2]))

        let removed = FeedbackDraft(sender: recorder, screenshot: Data([1, 2]))
        removed.text = "Hi"
        removed.removeScreenshot()
        await removed.send()
        XCTAssertNil(recorder.sent?.screenshot)
    }

    func testARefusedFeedbackShowsWhyAndCanBeSentAgain() async {
        let recorder = Recorder()
        recorder.reason = "503: busy"
        let model = FeedbackDraft(sender: recorder, screenshot: nil)
        model.text = "Hi"
        await model.send()
        XCTAssertEqual(model.phase, .failed("503: busy"))
        XCTAssertTrue(model.canSend)
    }
}
