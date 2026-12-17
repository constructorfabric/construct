import ConstructShared
import SwiftUI
import UIKit

/// What sends a feedback: the shared Kotlin client in the app, a double in the tests. It returns the reason when the
/// feedback was not sent.
protocol FeedbackSender {
    func send(text: String, liked: Bool?, screenshot: Data?) async -> String?
}

/// The shared client, with the address of the service from the build and the name of the person.
struct SharedFeedbackSender: FeedbackSender {
    static let infoKey = "ConstructFeedbackAddress"
    let construct: Construct
    /// The app makes one client and keeps it, as the shared client asks.
    private static let client = FeedbackClient.companion.create(
        address: (Bundle.main.object(forInfoDictionaryKey: infoKey) as? String) ?? ""
    )

    func send(text: String, liked: Bool?, screenshot: Data?) async -> String? {
        let feedback = Feedback(
            text: text,
            liked: liked.map { KotlinBoolean(bool: $0) },
            screenshot: screenshot.map { FeedbackIosKt.screenshotBytes(data: $0) }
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

/// The sheet's state: the text, the like or dislike, the screenshot (attached until removed) and the send.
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
    @Published private(set) var screenshot: Data?
    @Published private(set) var phase = Phase.editing
    private let sender: FeedbackSender

    init(sender: FeedbackSender, screenshot: Data?) {
        self.sender = sender
        self.screenshot = screenshot
    }

    var sending: Bool { phase == .sending }

    /// The service takes no feedback without a text, so a like or dislike goes with one.
    var canSend: Bool {
        !sending && !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    func removeScreenshot() { screenshot = nil }

    /// The screenshot after the person marked it up.
    func replaceScreenshot(_ data: Data) { screenshot = data }

    /// Likes, or dislikes, or takes the choice back when the same one is chosen again.
    func choose(_ like: Bool) { liked = liked == like ? nil : like }

    func send() async {
        guard canSend else { return }
        phase = .sending
        let reason = await sender.send(
            text: text.trimmingCharacters(in: .whitespacesAndNewlines),
            liked: liked,
            screenshot: screenshot
        )
        phase = reason.map { .failed($0) } ?? .sent
    }
}
