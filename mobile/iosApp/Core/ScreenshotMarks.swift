import SwiftUI
import UIKit

/// A mark the person puts on the screenshot, in units of the screenshot's own size (0 to 1 across and down): a box
/// that points at a spot, a stroke of the marker that hides what is under it, or the part of the screenshot to keep.
enum ScreenshotMark: Equatable {
    case highlight(CGRect)
    case marker([CGPoint])
    case crop(CGRect)

    /// The red of a highlight box, as the design draws it.
    static let highlightColor = UIColor(red: 0xE5 / 255, green: 0x48 / 255, blue: 0x4D / 255, alpha: 1)
    /// The whole screenshot, as a crop that keeps all of it.
    static let whole = CGRect(x: 0, y: 0, width: 1, height: 1)
    /// How thick a highlight's line and a marker's stroke are, as shares of the screenshot's shorter side.
    static let highlightLine: CGFloat = 0.006
    static let markerLine: CGFloat = 0.039
    /// The smallest box, stroke and crop that count: a tap draws nothing.
    static let smallestBox: CGFloat = 0.01
    static let smallestCrop: CGFloat = 0.05

    /// Whether the mark is too small to keep: a box under 1% a side, a stroke of one point, a crop under 5% a side.
    var tooSmall: Bool {
        switch self {
        case let .highlight(box): box.width < Self.smallestBox || box.height < Self.smallestBox
        case let .marker(points): points.count < 2
        case let .crop(box): box.width < Self.smallestCrop || box.height < Self.smallestCrop
        }
    }

    var isCrop: Bool {
        if case .crop = self { return true }
        return false
    }
}

extension Array where Element == ScreenshotMark {
    /// The part of the screenshot kept: the last crop, if there is one.
    var crop: CGRect? {
        for mark in reversed() {
            if case let .crop(box) = mark { return box }
        }
        return nil
    }

    /// The marks drawn on the screenshot, crops left out.
    var drawn: Int { filter { !$0.isCrop }.count }

    /// The marks as the person leaves the editor with them: none too small, and no crop that keeps the whole of it.
    var kept: [ScreenshotMark] {
        filter { mark in
            if mark.tooSmall { return false }
            if case let .crop(box) = mark { return box.width < 0.995 || box.height < 0.995 }
            return true
        }
    }

    /// What the screenshot row says under its title.
    var summary: String {
        var parts: [String] = []
        if drawn > 0 { parts.append("\(drawn) mark\(drawn > 1 ? "s" : "") added") }
        if crop != nil { parts.append("cropped") }
        let said = parts.joined(separator: ", ")
        let first = said.prefix(1).uppercased() + said.dropFirst()
        return (said.isEmpty ? "Attached automatically. " : first + ". ") + "Hide anything private before sending."
    }
}

enum ScreenshotPainter {
    /// The colour a marker stroke hides with: the foreground of the theme the person sees.
    static var hide: UIColor { UIColor(ConstructTheme.color(.foreground)).resolvedColor(with: .current) }
    /// The shade over the part of the screenshot a crop leaves out.
    static let cropShade = Color(red: 15 / 255, green: 23 / 255, blue: 42 / 255).opacity(0.5)
    static let handleSide: CGFloat = 12
    static let handleRadius: CGFloat = 2
    static let frameLine: CGFloat = 1.5

    /// Draws `marks` in a box of `size`, the screenshot's whole frame: highlights as red boxes, marker strokes in
    /// `hide`. Crops are not drawn here.
    static func draw(_ marks: [ScreenshotMark], in size: CGSize, hide: UIColor, context: CGContext) {
        let short = min(size.width, size.height)
        for mark in marks {
            switch mark {
            case let .highlight(box):
                let rect = CGRect(x: box.minX * size.width, y: box.minY * size.height,
                                  width: box.width * size.width, height: box.height * size.height)
                context.setFillColor(ScreenshotMark.highlightColor.withAlphaComponent(0.08).cgColor)
                context.fill(rect)
                context.setStrokeColor(ScreenshotMark.highlightColor.cgColor)
                context.setLineWidth(max(1, short * ScreenshotMark.highlightLine))
                context.stroke(rect)
            case let .marker(points):
                guard let first = points.first else { continue }
                context.setStrokeColor(hide.cgColor)
                context.setLineWidth(short * ScreenshotMark.markerLine)
                context.setLineCap(.round)
                context.setLineJoin(.round)
                context.beginPath()
                context.move(to: CGPoint(x: first.x * size.width, y: first.y * size.height))
                for point in points.dropFirst() {
                    context.addLine(to: CGPoint(x: point.x * size.width, y: point.y * size.height))
                }
                context.strokePath()
            case .crop:
                continue
            }
        }
    }

    /// The screenshot with the marks drawn on it and cut to the crop, as a PNG at the screenshot's own pixel size.
    static func png(of screenshot: UIImage, marks: [ScreenshotMark], hide: UIColor) -> Data? {
        guard let image = screenshot.cgImage else { return nil }
        let full = CGSize(width: image.width, height: image.height)
        let keep = marks.crop ?? ScreenshotMark.whole
        let out = CGSize(width: (keep.width * full.width).rounded(), height: (keep.height * full.height).rounded())
        guard out.width >= 1, out.height >= 1 else { return nil }
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = true
        return UIGraphicsImageRenderer(size: out, format: format).pngData { renderer in
            let context = renderer.cgContext
            context.translateBy(x: -keep.minX * full.width, y: -keep.minY * full.height)
            UIImage(cgImage: image).draw(in: CGRect(origin: .zero, size: full))
            draw(marks, in: full, hide: hide, context: context)
        }
    }

    /// The part kept framed and the rest dimmed; in Crop, handles on the frame's sides and corners.
    static func paintCrop(_ crop: CGRect, handles: Bool, in size: CGSize, context: GraphicsContext) {
        let frame = CGRect(x: crop.minX * size.width, y: crop.minY * size.height,
                           width: crop.width * size.width, height: crop.height * size.height)
        var outside = Path(CGRect(origin: .zero, size: size))
        outside.addRect(frame)
        context.fill(outside, with: .color(cropShade),
                     style: FillStyle(eoFill: true))
        guard handles else { return }
        context.stroke(Path(frame), with: .color(.white), lineWidth: frameLine)
        for spot in CropDrag.Side.allCases.map({ $0.point(of: frame) }) {
            let handle = CGRect(
                x: spot.x - handleSide / 2, y: spot.y - handleSide / 2, width: handleSide, height: handleSide
            )
            context.fill(Path(roundedRect: handle, cornerRadius: handleRadius), with: .color(.white))
            context.stroke(Path(roundedRect: handle, cornerRadius: handleRadius), with: .color(.black.opacity(0.4)),
                           lineWidth: 1)
        }
    }
}

/// A drag on the crop frame: which side or corner it holds, and the frame's sides as they move.
struct CropDrag: Equatable {
    enum Side: String, CaseIterable {
        case top, bottom, left, right, topLeft, topRight, bottomLeft, bottomRight

        /// Where the handle of the side sits on `frame`.
        func point(of frame: CGRect) -> CGPoint {
            switch self {
            case .top: CGPoint(x: frame.midX, y: frame.minY)
            case .bottom: CGPoint(x: frame.midX, y: frame.maxY)
            case .left: CGPoint(x: frame.minX, y: frame.midY)
            case .right: CGPoint(x: frame.maxX, y: frame.midY)
            case .topLeft: CGPoint(x: frame.minX, y: frame.minY)
            case .topRight: CGPoint(x: frame.maxX, y: frame.minY)
            case .bottomLeft: CGPoint(x: frame.minX, y: frame.maxY)
            case .bottomRight: CGPoint(x: frame.maxX, y: frame.maxY)
            }
        }
    }

    /// How far from a handle, in points, a finger still takes it.
    static let reach: CGFloat = 32

    let side: Side
    let box: CGRect

    /// The side whose handle is nearest `start` (in units of the screenshot) and within reach, if any.
    static func side(near start: CGPoint, of box: CGRect, in size: CGSize) -> Side? {
        let frame = CGRect(x: box.minX * size.width, y: box.minY * size.height,
                           width: box.width * size.width, height: box.height * size.height)
        let finger = CGPoint(x: start.x * size.width, y: start.y * size.height)
        let nearest = Side.allCases.min { first, second in
            hypot(first.point(of: frame).x - finger.x, first.point(of: frame).y - finger.y)
                < hypot(second.point(of: frame).x - finger.x, second.point(of: frame).y - finger.y)
        }
        guard let nearest else { return nil }
        let spot = nearest.point(of: frame)
        return hypot(spot.x - finger.x, spot.y - finger.y) <= reach ? nearest : nil
    }

    /// The frame with the held side moved to `point`, each side stopping 5% before the opposite one.
    func moved(to point: CGPoint) -> CGRect {
        let gap = ScreenshotMark.smallestCrop
        var left = box.minX, top = box.minY, right = box.maxX, bottom = box.maxY
        let name = side.rawValue.lowercased()
        if name.contains("left") { left = min(point.x, right - gap) }
        if name.contains("right") { right = max(point.x, left + gap) }
        if name.contains("top") { top = min(point.y, bottom - gap) }
        if name.contains("bottom") { bottom = max(point.y, top + gap) }
        return CGRect(x: left, y: top, width: right - left, height: bottom - top)
    }
}
