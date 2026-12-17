import QuickLook
import UIKit

/// The system's Markup over a screenshot: a `QLPreviewController` presented over the feedback sheet, with the system's
/// own Done. The system writes what the person drew into `file` and reports it, and the drawing is handed to `marked`.
@MainActor
final class ScreenshotMarkup: NSObject, QLPreviewControllerDataSource, QLPreviewControllerDelegate {
    private let file: URL
    private let marked: (Data) -> Void
    /// The markup on screen, kept alive while the system holds it only weakly.
    private static var shown: ScreenshotMarkup?

    init(file: URL, marked: @escaping (Data) -> Void) {
        self.file = file
        self.marked = marked
    }

    static func present(file: URL, marked: @escaping (Data) -> Void) {
        var top = FeedbackScreenshot.activeWindow()?.rootViewController
        while let next = top?.presentedViewController { top = next }
        guard let top else { return }
        let markup = ScreenshotMarkup(file: file, marked: marked)
        shown = markup
        let preview = QLPreviewController()
        preview.dataSource = markup
        preview.delegate = markup
        top.present(preview, animated: true)
    }

    nonisolated func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }

    nonisolated func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> QLPreviewItem {
        MainActor.assumeIsolated { file as NSURL }
    }

    nonisolated func previewController(
        _ controller: QLPreviewController, editingModeFor previewItem: QLPreviewItem
    ) -> QLPreviewItemEditingMode {
        .updateContents
    }

    nonisolated func previewController(
        _ controller: QLPreviewController, didUpdateContentsOf previewItem: QLPreviewItem
    ) {
        Task { @MainActor in self.handOver() }
    }

    nonisolated func previewControllerDidDismiss(_ controller: QLPreviewController) {
        Task { @MainActor in
            self.handOver()
            try? FileManager.default.removeItem(at: self.file)
            Self.shown = nil
        }
    }

    private func handOver() {
        if let drawing = try? Data(contentsOf: file) { marked(drawing) }
    }
}
