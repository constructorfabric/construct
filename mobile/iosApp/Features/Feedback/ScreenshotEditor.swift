import SwiftUI

/// The screenshot editor of the feedback window, as the desktop one: drag to draw a red box (Highlight), paint over a
/// detail to hide it (Marker), or drag the frame's edges and corners in to keep part of the screenshot (Crop). Two
/// fingers pinch to zoom up to 400% and move the zoomed screenshot; the zoom button goes back to 100%. Undo takes the
/// last mark back and Clear all of them; Cancel leaves the marks as they were, Done keeps the new ones.
struct ScreenshotEditor: View {
    enum Tool: String, CaseIterable {
        case highlight, marker, crop

        var title: String {
            switch self {
            case .highlight: "Highlight"
            case .marker: "Marker"
            case .crop: "Crop"
            }
        }

        var icon: String {
            switch self {
            case .highlight: "rectangle"
            case .marker: "highlighter"
            case .crop: "crop"
            }
        }
    }

    let screenshot: UIImage
    /// Called with the marks on Done, and with nil on Cancel.
    let finish: ([ScreenshotMark]?) -> Void
    @State private var marks: [ScreenshotMark]
    @State private var tool = Tool.highlight
    @State private var drawing = false
    @State private var start = CGPoint.zero
    @State private var cropDrag: CropDrag?
    @State private var zoom = ScreenshotZoom()

    init(screenshot: UIImage, marks: [ScreenshotMark], finish: @escaping ([ScreenshotMark]?) -> Void) {
        self.screenshot = screenshot
        self.finish = finish
        _marks = State(initialValue: marks)
    }

    var body: some View {
        VStack(spacing: ConstructTheme.Space.none) {
            HStack(spacing: ConstructTheme.Space.extraSmall) {
                Text("Edit screenshot")
                    .font(.system(size: ConstructTheme.TextSize.lead, weight: .semibold))
                    .foregroundColor(ConstructTheme.color(.foreground))
                    .accessibilityAddTraits(.isHeader)
                Spacer()
                Button(zoom.percent) { zoom = ScreenshotZoom() }
                    .buttonStyle(FeedbackButtonStyle(kind: .ghost))
                    .disabled(!zoom.zoomed)
                    .accessibilityLabel("Zoom \(zoom.percent), fit the screenshot")
                    .accessibilityIdentifier("editor-zoom")
                Button {
                    _ = marks.popLast()
                } label: {
                    Label("Undo", systemImage: "arrow.uturn.backward")
                }
                .buttonStyle(FeedbackButtonStyle(kind: .ghost))
                .disabled(marks.isEmpty)
                .accessibilityIdentifier("editor-undo")
                Button("Clear") { marks.removeAll() }
                    .buttonStyle(FeedbackButtonStyle(kind: .ghost))
                    .disabled(marks.isEmpty)
                    .accessibilityIdentifier("editor-clear")
            }
            .padding(FeedbackLayout.padding)
            canvas
                .padding(.horizontal, FeedbackLayout.padding)
            footer
        }
    }

    private var canvas: some View {
        GeometryReader { space in
            sheet(Self.fit(screenshot.size, in: space.size))
                .position(x: space.size.width / 2, y: space.size.height / 2)
        }
    }

    /// The screenshot at `size`, zoomed and moved, the marks over it, and the surface that takes the touches.
    private func sheet(_ size: CGSize) -> some View {
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Image(uiImage: screenshot)
                    .resizable()
                    .frame(width: size.width, height: size.height)
                Canvas(renderer: paint)
                    .frame(width: size.width, height: size.height)
            }
            .scaleEffect(zoom.scale)
            .offset(zoom.offset)
            .allowsHitTesting(false)
            EditorTouchSurface(
                stroke: { touch(touch: $0, size: size) },
                pinch: { factor, anchor in zoom = zoom.pinched(by: factor, at: anchor, in: size) },
                pan: { moved in zoom = zoom.panned(by: moved, in: size) }
            )
            .frame(width: size.width, height: size.height)
        }
        .frame(width: size.width, height: size.height)
        .clipped()
        .overlay(Rectangle().stroke(ConstructTheme.color(.border), lineWidth: ConstructTheme.ControlSize.stroke))
        .frame(width: size.width, height: size.height)
        .accessibilityElement()
        .accessibilityLabel("The screenshot. \(marks.summary)")
        .accessibilityIdentifier("editor-canvas")
    }

    private func paint(_ context: inout GraphicsContext, _ size: CGSize) {
        let shown = marks
        context.withCGContext { drawingContext in
            ScreenshotPainter.draw(shown, in: size, hide: ScreenshotPainter.hide, context: drawingContext)
        }
        if let crop = shown.crop {
            ScreenshotPainter.paintCrop(crop, handles: tool == .crop, in: size, context: context)
        }
    }

    private var footer: some View {
        HStack(spacing: ConstructTheme.Space.small) {
            HStack(spacing: ConstructTheme.Space.none) {
                ForEach(Tool.allCases, id: \.self) { item in
                    Button { choose(item) } label: {
                        Image(systemName: item.icon)
                            .frame(width: FeedbackLayout.control, height: FeedbackLayout.control)
                    }
                    .buttonStyle(FeedbackButtonStyle(kind: .outline, pressed: tool == item))
                    .accessibilityLabel(item.title)
                    .accessibilityAddTraits(tool == item ? .isSelected : [])
                    .accessibilityIdentifier("editor-\(item.rawValue)")
                }
            }
            Spacer()
            Button("Cancel") { finish(nil) }
                .buttonStyle(FeedbackButtonStyle(kind: .ghost))
                .accessibilityIdentifier("editor-cancel")
            Button("Done") { finish(marks.kept) }
                .buttonStyle(FeedbackButtonStyle(kind: .primary))
                .accessibilityIdentifier("editor-done")
        }
        .padding(FeedbackLayout.padding)
        .overlay(alignment: .top) { FeedbackRule() }
    }

    /// Picks a tool; Crop starts with a frame round the whole screenshot when there is none yet.
    private func choose(_ next: Tool) {
        tool = next
        if next == .crop && marks.crop == nil {
            marks.append(.crop(ScreenshotMark.whole))
        }
    }

    /// Draws with one finger, or moves the crop's frame; a pinch or a pan that cancels the touch takes back the mark
    /// it started.
    private func touch(touch: EditorStroke, size: CGSize) {
        switch touch {
        case let .began(location):
            start = zoom.unit(of: location, in: size)
            if tool == .crop {
                moveCrop(start: start, to: start, size: size)
            } else {
                drawing = true
                marks.append(tool == .marker ? .marker([start]) : .highlight(CGRect(origin: start, size: .zero)))
            }
        case let .moved(location):
            let point = zoom.unit(of: location, in: size)
            if tool == .crop {
                moveCrop(start: start, to: point, size: size)
            } else if drawing, let last = marks.indices.last {
                marks[last] = Self.grow(marks[last], start: start, to: point)
            }
        case .ended:
            if drawing, let last = marks.last, last.tooSmall { marks.removeLast() }
            drawing = false
            cropDrag = nil
        case .cancelled:
            if drawing { marks.removeLast() }
            drawing = false
            cropDrag = nil
        }
    }

    /// Moves the crop's edge or corner the touch started on, each side stopping 5% before the opposite one.
    private func moveCrop(start: CGPoint, to point: CGPoint, size: CGSize) {
        guard let index = marks.lastIndex(where: \.isCrop), case let .crop(box) = marks[index] else { return }
        if cropDrag == nil {
            let seen = CGSize(width: size.width * zoom.scale, height: size.height * zoom.scale)
            guard let side = CropDrag.side(near: start, of: box, in: seen) else { return }
            cropDrag = CropDrag(side: side, box: box)
        }
        guard let drag = cropDrag else { return }
        marks[index] = .crop(drag.moved(to: point))
    }

    /// The mark being drawn, grown to `point`.
    static func grow(_ mark: ScreenshotMark, start: CGPoint, to point: CGPoint) -> ScreenshotMark {
        switch mark {
        case .highlight:
            .highlight(CGRect(x: min(start.x, point.x), y: min(start.y, point.y),
                              width: abs(point.x - start.x), height: abs(point.y - start.y)))
        case let .marker(points):
            .marker(points + [point])
        case .crop:
            mark
        }
    }

    /// The size the screenshot takes in `space`, whole and with its own proportions.
    static func fit(_ image: CGSize, in space: CGSize) -> CGSize {
        guard image.width > 0, image.height > 0 else { return .zero }
        let scale = min(space.width / image.width, space.height / image.height)
        return CGSize(width: image.width * scale, height: image.height * scale)
    }
}
