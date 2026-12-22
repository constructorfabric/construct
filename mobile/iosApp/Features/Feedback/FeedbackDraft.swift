import ConstructShared
import SwiftUI
import UIKit

/// Where a feedback was written: the app's version and build, the system and its version, and the page.
struct FeedbackContext: Equatable {
    let appVersion: String
    let system: String
    let page: String

    /// The context of the running app on `page`.
    @MainActor
    static func current(page: Page) -> FeedbackContext {
        let info = Bundle.main.infoDictionary
        let version = info?["CFBundleShortVersionString"] as? String ?? ""
        let build = info?["CFBundleVersion"] as? String ?? ""
        return FeedbackContext(
            appVersion: build.isEmpty ? version : "\(version) (\(build))",
            system: "\(UIDevice.current.systemName) \(UIDevice.current.systemVersion)",
            page: page.title
        )
    }

    /// The line under the form that says what is sent with the feedback.
    var alsoSends: String { "Also sends: Construct \(appVersion) · \(system) · \(page) page" }
}

/// What one feedback sends: the text, the like or dislike, the screenshot, the email when the person may be contacted,
/// and where it was written.
struct FeedbackMessage: Equatable {
    let text: String
    let liked: Bool?
    let screenshot: Data?
    let email: String?
    let context: FeedbackContext
}

/// What sends a feedback: the shared Kotlin client in the app, a double in the tests. It returns the reason when the
/// feedback was not sent.
protocol FeedbackSender {
    func send(_ message: FeedbackMessage) async -> String?
}

/// The shared client, with the address of the service from the build and the name of the person.
struct SharedFeedbackSender: FeedbackSender {
    static let infoKey = "ConstructFeedbackAddress"
    let construct: Construct
    /// The app makes one client and keeps it, as the shared client asks.
    private static let client = FeedbackClient.companion.create(address: address)

    /// The address of the service from the build. The screenshot run sends to a closed port instead, so that it shows
    /// a refused send and never reaches a service that runs on the Mac.
    private static var address: String {
        #if DEBUG && targetEnvironment(simulator)
        if ProcessInfo.processInfo.arguments.contains("--design-shots") { return "http://127.0.0.1:9" }
        #endif
        return (Bundle.main.object(forInfoDictionaryKey: infoKey) as? String) ?? ""
    }

    func send(_ message: FeedbackMessage) async -> String? {
        let feedback = Feedback(
            text: message.text,
            liked: message.liked.map { KotlinBoolean(bool: $0) },
            screenshot: message.screenshot.map { FeedbackIosKt.screenshotBytes(data: $0) },
            email: message.email,
            appVersion: message.context.appVersion,
            system: message.context.system,
            page: message.context.page
        )
        do {
            let result = try await Self.client.send(feedback: feedback, name: await name())
            return (result as? OutcomeFailed).map { Self.say($0.error) }
        } catch {
            return Self.say(error.localizedDescription)
        }
    }

    /// What the person reads: a refusal of the client or the service as it is, a failure to reach the service as
    /// one line they can act on.
    static func say(_ reason: String) -> String {
        let line = reason.split(whereSeparator: \.isNewline).first.map(String.init) ?? reason
        let unreachable = line.contains("Error Domain") || line.hasPrefix("Exception") || line.isEmpty
        return unreachable ? "the service could not be reached. Check the connection and try again." : line
    }

    /// The name in the linked profile, else the name of the phone.
    private func name() async -> String {
        var facts: MemoryFacts?
        do {
            for try await read in construct.memoryFacts {
                facts = (read as? OutcomeOk<MemoryFacts>)?.value
                break
            }
        } catch {
            facts = nil
        }
        let device = await MainActor.run { UIDevice.current.name }
        return facts?.feedbackName(deviceName: device) ?? device
    }
}

/// A feedback closed without sending, kept for the next time the window opens while the app runs. A screenshot the
/// person marked up is kept with its marks; one they did not touch is taken again of the screen they are on then.
struct KeptFeedback: Equatable {
    var text = ""
    var liked: Bool?
    var contact = false
    var email = ""
    var markedScreenshot: Data?
    var marks: [ScreenshotMark] = []
}

/// Holds the kept feedback for as long as the app runs.
@MainActor
final class FeedbackKeeper {
    static let shared = FeedbackKeeper()
    var kept: KeptFeedback?
}

/// The window's state: the text, the like or dislike, the screenshot taken when it opened (attached until removed,
/// and added back on request) with the person's marks, whether the person may be contacted and at which email, and the
/// send.
@MainActor
final class FeedbackDraft: ObservableObject {
    enum Phase: Equatable {
        case editing
        case sending
        case sent
        case failed(String)
    }

    @Published var text = ""
    @Published var liked: Bool?
    @Published var contact = false
    @Published var email = ""
    /// Whether the screenshot goes with the feedback.
    @Published private(set) var attached: Bool
    @Published private(set) var marks: [ScreenshotMark] = []
    /// The screenshot with the marks drawn on it and cut to the crop: what the row shows and what is sent.
    @Published private(set) var preview: UIImage?
    @Published private(set) var phase = Phase.editing
    let context: FeedbackContext
    /// The screenshot as it was taken, without marks.
    let original: UIImage?
    private let originalData: Data?
    private let sender: FeedbackSender
    private let keeper: FeedbackKeeper

    init(sender: FeedbackSender, screenshot: Data?, context: FeedbackContext, keeper: FeedbackKeeper = .shared) {
        self.sender = sender
        self.context = context
        self.keeper = keeper
        let kept = keeper.kept
        let marked = kept?.markedScreenshot.flatMap { data in kept?.marks.isEmpty == false ? data : nil }
        originalData = marked ?? screenshot
        original = originalData.flatMap(UIImage.init(data:))
        attached = original != nil
        if let kept {
            text = kept.text
            liked = kept.liked
            contact = kept.contact
            email = kept.email
            if marked != nil { marks = kept.marks }
        }
        repaint()
    }

    /// The PNG that is sent: the screenshot as taken when it has no marks, else drawn with them.
    var screenshot: Data? {
        guard attached, let original else { return nil }
        if marks.isEmpty { return originalData }
        return ScreenshotPainter.png(of: original, marks: marks, hide: ScreenshotPainter.hide)
    }

    private func repaint() {
        guard attached, let original else {
            preview = nil
            return
        }
        let drawn = ScreenshotPainter.png(of: original, marks: marks, hide: ScreenshotPainter.hide)
        preview = marks.isEmpty ? original : drawn.flatMap(UIImage.init(data:))
    }

    var sending: Bool { phase == .sending }

    /// Whether the email field holds an address, as the shared client checks it.
    var emailIsAddress: Bool { FeedbackClientKt.looksLikeEmail(email: email) }

    /// A text, a like or a dislike is enough to send; a person who may be contacted gives an address.
    var canSend: Bool {
        let said = !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || liked != nil
        return !sending && said && (!contact || emailIsAddress)
    }

    /// Leaves the screenshot out, and its marks with it.
    func removeScreenshot() {
        attached = false
        marks = []
        repaint()
    }

    /// Attaches the screenshot taken when the window opened again, without marks.
    func addScreenshot() {
        attached = original != nil
        repaint()
    }

    /// The marks the person left the editor with.
    func mark(_ marks: [ScreenshotMark]) {
        self.marks = marks.kept
        repaint()
    }

    /// Likes, or dislikes, or takes the choice back when the same one is chosen again.
    func choose(_ like: Bool) { liked = liked == like ? nil : like }

    /// Keeps what the person wrote when the sheet closes before it was sent; a sent feedback keeps nothing.
    func closed() {
        guard phase != .sent else { return }
        let marked = attached && !marks.isEmpty
        let draft = KeptFeedback(
            text: text, liked: liked, contact: contact, email: email,
            markedScreenshot: marked ? originalData : nil, marks: marked ? marks : []
        )
        keeper.kept = draft == KeptFeedback() ? nil : draft
    }

    func send() async {
        guard canSend else { return }
        phase = .sending
        let reason = await sender.send(
            FeedbackMessage(
                text: text.trimmingCharacters(in: .whitespacesAndNewlines),
                liked: liked,
                screenshot: screenshot,
                email: contact ? email.trimmingCharacters(in: .whitespacesAndNewlines) : nil,
                context: context
            )
        )
        phase = reason.map { .failed($0) } ?? .sent
        if phase == .sent { keeper.kept = nil }
    }
}
