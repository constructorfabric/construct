import CoreGraphics

/// How far the screenshot in the editor is zoomed and moved, as the desktop editor zooms: from 100% to 400%, never
/// moved past its own edges. The screenshot is scaled about its centre and then moved by `offset`, in points.
struct ScreenshotZoom: Equatable {
    static let least: CGFloat = 1
    static let most: CGFloat = 4

    var scale: CGFloat = least
    var offset: CGSize = .zero

    var zoomed: Bool { scale > Self.least }

    /// What the zoom button says, as the desktop's does.
    var percent: String { "\(Int((scale * 100).rounded()))%" }

    /// The zoom after a pinch grew by `factor` about `anchor`, a point of the view of `size`: the part of the
    /// screenshot under the fingers stays under them.
    func pinched(by factor: CGFloat, at anchor: CGPoint, in size: CGSize) -> ScreenshotZoom {
        let next = min(Self.most, max(Self.least, scale * factor))
        let held = CGPoint(x: anchor.x - size.width / 2, y: anchor.y - size.height / 2)
        let under = CGPoint(x: (held.x - offset.width) / scale, y: (held.y - offset.height) / scale)
        let moved = CGSize(width: held.x - under.x * next, height: held.y - under.y * next)
        return ScreenshotZoom(scale: next, offset: moved).kept(in: size)
    }

    /// The zoom after two fingers moved the screenshot by `translation`.
    func panned(by translation: CGSize, in size: CGSize) -> ScreenshotZoom {
        ScreenshotZoom(
            scale: scale,
            offset: CGSize(width: offset.width + translation.width, height: offset.height + translation.height)
        ).kept(in: size)
    }

    /// The point of the screenshot, 0 to 1 across and down, under `location`, a point of the view of `size`.
    func unit(of location: CGPoint, in size: CGSize) -> CGPoint {
        let across = (location.x - size.width / 2 - offset.width) / scale + size.width / 2
        let down = (location.y - size.height / 2 - offset.height) / scale + size.height / 2
        return CGPoint(
            x: min(1, max(0, across / max(size.width, 1))),
            y: min(1, max(0, down / max(size.height, 1)))
        )
    }

    /// The same zoom, moved back so that the screenshot still covers the view.
    private func kept(in size: CGSize) -> ScreenshotZoom {
        let roomX = (scale - 1) * size.width / 2
        let roomY = (scale - 1) * size.height / 2
        return ScreenshotZoom(
            scale: scale,
            offset: CGSize(
                width: min(roomX, max(-roomX, offset.width)),
                height: min(roomY, max(-roomY, offset.height))
            )
        )
    }
}
