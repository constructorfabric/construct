@testable import Construct
import ConstructShared
import SwiftUI
import XCTest

/// A shake of the phone opens the feedback sheet on a page that allows it, and not on the Glasshouse page.
@MainActor
final class FeedbackShakeTests: XCTestCase {
    private struct Quiet: FeedbackSender {
        func send(_ message: FeedbackMessage) async -> String? { nil }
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

/// What the sheet sends and when it can.
@MainActor
final class FeedbackDraftTests: XCTestCase {
    private final class Recorder: FeedbackSender, @unchecked Sendable {
        var sent: FeedbackMessage?
        var reason: String?
        func send(_ message: FeedbackMessage) async -> String? {
            sent = message
            return reason
        }
    }

    private let context = FeedbackContext(appVersion: "1.0 (7)", system: "iOS 27.2", page: "Chat")
    /// A white PNG of 100 by 50 pixels, and a grey one, as a screenshot is.
    private let white = FeedbackDraftTests.png(.white)
    private let grey = FeedbackDraftTests.png(.gray)

    private static func png(_ color: UIColor) -> Data {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        return UIGraphicsImageRenderer(size: CGSize(width: 100, height: 50), format: format).pngData { context in
            color.setFill()
            context.fill(CGRect(x: 0, y: 0, width: 100, height: 50))
        }
    }

    /// The colour of the pixel at (`across`, `down`) of a PNG, as red, green and blue from 0 to 255.
    private func pixel(_ png: Data?, _ across: Int, _ down: Int) -> [Int] {
        guard let png, let image = UIImage(data: png)?.cgImage,
              let data = image.dataProvider?.data, let bytes = CFDataGetBytePtr(data) else { return [] }
        let start = down * image.bytesPerRow + across * image.bitsPerPixel / 8
        return [Int(bytes[start]), Int(bytes[start + 1]), Int(bytes[start + 2])]
    }
    /// A keeper of its own for each test, so that a kept draft does not reach another test.
    private var keeper = FeedbackKeeper()

    override func setUp() async throws {
        keeper = FeedbackKeeper()
    }

    func testTheScreenshotReachesKotlinByteForByte() {
        let png = Data((0..<5_000).map { UInt8(truncatingIfNeeded: $0 &* 7) })
        let bytes = FeedbackIosKt.screenshotBytes(data: png)
        XCTAssertEqual(Int(bytes.size), png.count)
        XCTAssertEqual((0..<png.count).map { UInt8(bitPattern: bytes.get(index: Int32($0))) }, Array(png))
        XCTAssertEqual(FeedbackIosKt.screenshotBytes(data: Data()).size, 0)
    }

    func testATextOrALikeOrADislikeIsEnoughToSend() async {
        let recorder = Recorder()
        let model = FeedbackDraft(sender: recorder, screenshot: nil, context: context, keeper: keeper)
        XCTAssertFalse(model.canSend)
        model.text = "  \n "
        XCTAssertFalse(model.canSend)
        model.choose(false)
        XCTAssertTrue(model.canSend, "a dislike alone is enough")
        model.choose(false)
        XCTAssertNil(model.liked)
        XCTAssertFalse(model.canSend)
        model.text = "Too dim"
        XCTAssertTrue(model.canSend)

        let liked = FeedbackDraft(sender: recorder, screenshot: nil, context: context, keeper: keeper)
        liked.choose(true)
        await liked.send()
        XCTAssertEqual(recorder.sent?.text, "")
        XCTAssertEqual(recorder.sent?.liked, true)
    }

    func testTheReasonTheSheetShowsIsOneLineThePersonCanActOn() {
        XCTAssertEqual(SharedFeedbackSender.say("the text is empty"), "the text is empty")
        XCTAssertEqual(SharedFeedbackSender.say("413: too big\nmore"), "413: too big")
        let unreachable = SharedFeedbackSender.say("Exception in http request: Error Domain=NSURLErrorDomain")
        XCTAssertTrue(unreachable.hasSuffix("Check the connection and try again."))
    }

    func testTheScreenshotIsSentUntilItIsRemoved() async {
        let recorder = Recorder()
        let model = FeedbackDraft(sender: recorder, screenshot: white, context: context, keeper: keeper)
        model.text = " Too dim "
        model.choose(true)
        await model.send()
        XCTAssertEqual(model.phase, .sent)
        XCTAssertEqual(recorder.sent?.text, "Too dim")
        XCTAssertEqual(recorder.sent?.liked, true)
        XCTAssertEqual(recorder.sent?.screenshot, white, "a screenshot with no marks is sent as it was taken")

        let removed = FeedbackDraft(sender: recorder, screenshot: white, context: context, keeper: keeper)
        removed.text = "Hi"
        removed.removeScreenshot()
        await removed.send()
        XCTAssertNil(recorder.sent?.screenshot)
    }

    func testARefusedFeedbackShowsWhyAndCanBeSentAgain() async {
        let recorder = Recorder()
        recorder.reason = "503: busy"
        let model = FeedbackDraft(sender: recorder, screenshot: nil, context: context, keeper: keeper)
        model.text = "Hi"
        await model.send()
        XCTAssertEqual(model.phase, .failed("503: busy"))
        XCTAssertTrue(model.canSend)
    }

    func testTheFeedbackSaysWhereItWasWrittenAndGivesTheEmailOnlyWhenThePersonMayBeContacted() async {
        let recorder = Recorder()
        let model = FeedbackDraft(sender: recorder, screenshot: nil, context: context, keeper: keeper)
        model.text = "Hi"
        model.email = "ada@example.test"
        await model.send()
        XCTAssertEqual(recorder.sent?.context, context)
        XCTAssertNil(recorder.sent?.email)

        let contacted = FeedbackDraft(sender: recorder, screenshot: nil, context: context, keeper: keeper)
        contacted.text = "Hi"
        contacted.contact = true
        contacted.email = " ada@example.test "
        await contacted.send()
        XCTAssertEqual(recorder.sent?.email, "ada@example.test")
    }

    func testAPersonWhoMayBeContactedGivesAnAddressBeforeSend() {
        let model = FeedbackDraft(sender: Recorder(), screenshot: nil, context: context, keeper: keeper)
        model.text = "Hi"
        model.contact = true
        XCTAssertFalse(model.canSend)
        model.email = "ada at example"
        XCTAssertFalse(model.canSend)
        model.email = "ada@example.test"
        XCTAssertTrue(model.canSend)
        model.contact = false
        model.email = "not one"
        XCTAssertTrue(model.canSend)
    }

    func testTheLineSaysWhatElseIsSent() {
        XCTAssertEqual(context.alsoSends, "Also sends: Construct 1.0 (7) · iOS 27.2 · Chat page")
    }

    func testClosingUnsentKeepsTheDraftAndAMarkedUpScreenshotForTheNextSheet() {
        let first = FeedbackDraft(sender: Recorder(), screenshot: white, context: context, keeper: keeper)
        first.text = "Too dim"
        first.choose(false)
        first.contact = true
        first.email = "ada@example.test"
        first.closed()

        let next = FeedbackDraft(sender: Recorder(), screenshot: grey, context: context, keeper: keeper)
        XCTAssertEqual(next.text, "Too dim")
        XCTAssertEqual(next.liked, false)
        XCTAssertTrue(next.contact)
        XCTAssertEqual(next.email, "ada@example.test")
        XCTAssertEqual(next.screenshot, grey, "an untouched screenshot is taken again of the screen now")

        let box = ScreenshotMark.highlight(CGRect(x: 0.2, y: 0.2, width: 0.5, height: 0.5))
        next.mark([box])
        next.closed()
        let marked = FeedbackDraft(sender: Recorder(), screenshot: white, context: context, keeper: keeper)
        XCTAssertEqual(marked.marks, [box], "the person's marks are kept")
        XCTAssertEqual(pixel(marked.screenshot, 99, 49), [128, 128, 128], "with the screenshot they were drawn on")
    }

    func testASentFeedbackKeepsNothingAndAnEmptyOneIsNotKept() async {
        let model = FeedbackDraft(sender: Recorder(), screenshot: nil, context: context, keeper: keeper)
        model.text = "Hi"
        model.closed()
        XCTAssertNotNil(keeper.kept)
        let again = FeedbackDraft(sender: Recorder(), screenshot: nil, context: context, keeper: keeper)
        await again.send()
        again.closed()
        XCTAssertNil(keeper.kept)

        FeedbackDraft(sender: Recorder(), screenshot: white, context: context, keeper: keeper).closed()
        XCTAssertNil(keeper.kept)
    }

    func testTheSentScreenshotHasTheMarksDrawnOnItAndIsCutToTheCrop() async {
        let recorder = Recorder()
        let model = FeedbackDraft(sender: recorder, screenshot: grey, context: context, keeper: keeper)
        model.text = "Hi"
        model.mark([
            .highlight(CGRect(x: 0.1, y: 0.1, width: 0.3, height: 0.6)),
            .marker([CGPoint(x: 0.6, y: 0.5), CGPoint(x: 0.9, y: 0.5)]),
            .crop(CGRect(x: 0, y: 0, width: 1, height: 1)),
            .highlight(CGRect(x: 0.5, y: 0.5, width: 0.001, height: 0.4))
        ])
        XCTAssertEqual(model.marks.count, 2, "a crop of the whole screenshot and a box too thin are dropped")
        XCTAssertEqual(model.marks.summary, "2 marks added. Hide anything private before sending.")
        await model.send()
        let sent = recorder.sent?.screenshot
        let line = pixel(sent, 10, 15)
        XCTAssertGreaterThan(line[0] - line[1], 40, "the highlight's red line: \(line)")
        XCTAssertNotEqual(pixel(sent, 75, 25), [128, 128, 128], "the marker hides what is under it")
        XCTAssertEqual(pixel(sent, 95, 5), [128, 128, 128], "the rest is as it was")

        model.mark(model.marks + [.crop(CGRect(x: 0.5, y: 0, width: 0.5, height: 0.5))])
        XCTAssertEqual(model.marks.summary, "2 marks added, cropped. Hide anything private before sending.")
        let cropped = model.screenshot.flatMap(UIImage.init(data:))?.cgImage
        XCTAssertEqual([cropped?.width, cropped?.height], [50, 25])
    }

    func testTheScreenshotCanBeRemovedAndAddedBackWithoutItsMarks() {
        let model = FeedbackDraft(sender: Recorder(), screenshot: white, context: context, keeper: keeper)
        model.mark([.highlight(CGRect(x: 0.1, y: 0.1, width: 0.3, height: 0.3))])
        model.removeScreenshot()
        XCTAssertFalse(model.attached)
        XCTAssertNil(model.screenshot)
        model.addScreenshot()
        XCTAssertTrue(model.attached)
        XCTAssertEqual(model.marks, [])
        XCTAssertEqual(model.screenshot, white)
        XCTAssertEqual([ScreenshotMark]().summary, "Attached automatically. Hide anything private before sending.")
    }

    func testACropSideStopsShortOfTheOppositeOneAndOnlyAHandleWithinReachIsTaken() {
        let box = CGRect(x: 0.2, y: 0.2, width: 0.6, height: 0.6)
        let size = CGSize(width: 300, height: 600)
        XCTAssertEqual(CropDrag.side(near: CGPoint(x: 0.8, y: 0.8), of: box, in: size), .bottomRight)
        XCTAssertEqual(CropDrag.side(near: CGPoint(x: 0.5, y: 0.21), of: box, in: size), .top)
        XCTAssertNil(CropDrag.side(near: CGPoint(x: 0.5, y: 0.5), of: box, in: size))
        let moved = CropDrag(side: .left, box: box).moved(to: CGPoint(x: 0.95, y: 0.5))
        XCTAssertEqual(moved.minX, 0.75, accuracy: 0.0001)
        XCTAssertEqual(moved.maxX, 0.8, accuracy: 0.0001)
        let corner = CropDrag(side: .topLeft, box: box).moved(to: CGPoint(x: 0.3, y: 0.4))
        XCTAssertEqual(corner, CGRect(x: 0.3, y: 0.4, width: 0.5, height: 0.4))
    }

    func testADragGrowsABoxFromWhereItStartedAndAStrokeByEachPoint() {
        let start = CGPoint(x: 0.6, y: 0.6)
        guard case let .highlight(box) = ScreenshotEditor.grow(.highlight(.zero), start: start,
                                                                to: CGPoint(x: 0.2, y: 0.8)) else {
            return XCTFail("a box grows into a box")
        }
        XCTAssertEqual(box.minX, 0.2, accuracy: 0.0001)
        XCTAssertEqual(box.minY, 0.6, accuracy: 0.0001)
        XCTAssertEqual(box.width, 0.4, accuracy: 0.0001)
        XCTAssertEqual(box.height, 0.2, accuracy: 0.0001)
        XCTAssertEqual(
            ScreenshotEditor.grow(.marker([start]), start: start, to: CGPoint(x: 0.7, y: 0.6)),
            .marker([start, CGPoint(x: 0.7, y: 0.6)])
        )
        XCTAssertEqual(ScreenshotZoom().unit(of: CGPoint(x: -5, y: 150), in: CGSize(width: 100, height: 100)),
                       CGPoint(x: 0, y: 1))
        let fitted = ScreenshotEditor.fit(CGSize(width: 1206, height: 2622), in: CGSize(width: 300, height: 300))
        XCTAssertEqual(fitted.height, 300, accuracy: 0.001)
    }

    func testAPinchZoomsAboutTheFingersFrom100To400PercentAndKeepsTheScreenshotInView() {
        let size = CGSize(width: 200, height: 400)
        let corner = CGPoint(x: 50, y: 100)
        let zoom = ScreenshotZoom().pinched(by: 2, at: corner, in: size)
        XCTAssertEqual(zoom.scale, 2)
        XCTAssertEqual(zoom.percent, "200%")
        let under = zoom.unit(of: corner, in: size)
        XCTAssertEqual(under.x, 0.25, accuracy: 0.0001, "the point under the fingers stays under them")
        XCTAssertEqual(under.y, 0.25, accuracy: 0.0001)
        XCTAssertEqual(zoom.pinched(by: 10, at: corner, in: size).scale, ScreenshotZoom.most)
        XCTAssertEqual(zoom.pinched(by: 0.1, at: corner, in: size), ScreenshotZoom())

        let far = zoom.panned(by: CGSize(width: 1_000, height: -1_000), in: size)
        XCTAssertEqual(far.offset, CGSize(width: 100, height: -200), "it stops where the screenshot's edge is")
        XCTAssertEqual(far.unit(of: .zero, in: size), CGPoint(x: 0, y: 0.5))
        XCTAssertEqual(ScreenshotZoom().panned(by: CGSize(width: 30, height: 30), in: size).offset, .zero,
                       "at 100% there is nothing to move")
    }
}
