@testable import Construct
import QuickLook
import XCTest

/// What the person draws in the system's Markup reaches the feedback: when the system reports the file saved, and
/// again when the Markup closes; then the temporary file goes.
@MainActor
final class ScreenshotMarkupTests: XCTestCase {
    private var file: URL!

    override func setUp() async throws {
        file = FileManager.default.temporaryDirectory.appendingPathComponent("markup-\(UUID().uuidString).png")
        try Data("before".utf8).write(to: file)
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: file)
    }

    func testTheSavedDrawingIsHandedOverAndTheFileGoesWhenTheMarkupCloses() async throws {
        var handed: [Data] = []
        let markup = ScreenshotMarkup(file: file) { handed.append($0) }
        let preview = QLPreviewController()
        try Data("drawn".utf8).write(to: file)

        markup.previewController(preview, didUpdateContentsOf: file as NSURL)
        try await waitUntil { handed.count == 1 }
        XCTAssertEqual(handed, [Data("drawn".utf8)])

        markup.previewControllerDidDismiss(preview)
        try await waitUntil { handed.count == 2 }
        XCTAssertEqual(handed.last, Data("drawn".utf8))
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.path))
    }

    private func waitUntil(_ done: () -> Bool) async throws {
        for _ in 0..<50 where !done() {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        XCTAssertTrue(done())
    }
}
