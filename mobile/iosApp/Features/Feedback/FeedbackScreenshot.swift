import UIKit

/// The screenshot a feedback carries by default: the window as the person sees it when they shake the phone.
enum FeedbackScreenshot {
    static func capture(of window: UIWindow?) -> Data? {
        guard let window, window.bounds.width > 0, window.bounds.height > 0 else { return nil }
        return UIGraphicsImageRenderer(bounds: window.bounds).pngData { _ in
            window.drawHierarchy(in: window.bounds, afterScreenUpdates: false)
        }
    }

    /// The key window of the foreground scene.
    static func activeWindow() -> UIWindow? {
        UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .filter { $0.activationState == .foregroundActive }
            .flatMap(\.windows)
            .first(where: \.isKeyWindow)
    }
}
