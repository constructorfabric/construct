import SwiftUI
import UIKit

extension Notification.Name {
    /// Posted when the person shakes the phone, by whichever window the shake reached.
    static let constructShaken = Notification.Name("ConstructShaken")
    /// Posted when the person asks for the feedback sheet from Settings; it opens as a shake would, over the window
    /// the post names, or the active one.
    static let constructFeedbackAsked = Notification.Name("ConstructFeedbackAsked")
}

/// A shake reaches the window when nothing before it in the responder chain takes it, so the window reports it once
/// and the shell decides what it means.
extension UIWindow {
    override open func motionEnded(_ motion: UIEvent.EventSubtype, with event: UIEvent?) {
        super.motionEnded(motion, with: event)
        if motion == .motionShake {
            NotificationCenter.default.post(name: .constructShaken, object: self)
        }
    }
}

enum FeedbackShake {
    /// Whether a shake opens the feedback sheet: on every page but Glasshouse (its page is a secure window, no
    /// screenshot of it may be kept), and not while the sheet is already open.
    static func opens(on page: Page, sheetOpen: Bool) -> Bool {
        page != .glasshouse && !sheetOpen
    }
}

/// Opens the feedback sheet when the phone is shaken on a page that allows it. The window of the shake is the one
/// that is captured, so the screenshot is of the screen the person was on.
struct FeedbackOnShake: ViewModifier {
    let page: Page
    let sender: () -> FeedbackSender
    @State var model: FeedbackDraft?

    func body(content: Content) -> some View {
        content
            .onReceive(NotificationCenter.default.publisher(for: .constructShaken)) { shake in
                openFeedback(from: shake.object as? UIWindow)
            }
            .onReceive(NotificationCenter.default.publisher(for: .constructFeedbackAsked)) { asked in
                openFeedback(from: asked.object as? UIWindow)
            }
            #if DEBUG && targetEnvironment(simulator)
            .task {
                // The screenshot run cannot shake a Simulator, so it asks for the shake at launch.
                guard ProcessInfo.processInfo.arguments.contains("--design-shots-shake") else { return }
                try? await Task.sleep(nanoseconds: 1_500_000_000)
                openFeedback(from: FeedbackScreenshot.activeWindow())
            }
            #endif
            .sheet(item: $model) { model in
                FeedbackScreen(model: model) { self.model = nil }
            }
    }
}

extension FeedbackDraft: Identifiable {}

extension FeedbackOnShake {
    /// Opens the feedback sheet over the screen the person is on, with a screenshot of it, unless the page does not
    /// allow it, a sheet is open already (this one, or one of a page), or the window is not there to capture.
    func openFeedback(from shaken: UIWindow?) {
        let window = shaken ?? FeedbackScreenshot.activeWindow()
        let covered = window?.rootViewController?.presentedViewController != nil
        guard FeedbackShake.opens(on: page, sheetOpen: model != nil || covered) else { return }
        model = FeedbackDraft(
            sender: sender(),
            screenshot: FeedbackScreenshot.capture(of: window),
            context: .current(page: page)
        )
    }
}

extension View {
    /// A shake, or Send feedback in Settings, opens the feedback sheet, on every page but Glasshouse.
    func feedbackOnShake(page: Page, sender: @escaping () -> FeedbackSender) -> some View {
        modifier(FeedbackOnShake(page: page, sender: sender))
    }
}
