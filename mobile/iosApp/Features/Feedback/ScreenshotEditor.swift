import SwiftUI

/// The screenshot editor of the feedback window, as the desktop one: drag to draw a red box (Highlight), paint over a
/// detail to hide it (Marker), or drag the frame's edges and corners in to keep part of the screenshot (Crop). Undo
/// takes the last mark back and Clear all of them; Cancel leaves the marks as they were, Done keeps the new ones.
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
    @State private var cropDrag: CropDrag?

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

    /// The screenshot at `size`, the marks over it, and the surface that takes the drags.
    private func sheet(_ size: CGSize) -> some View {
        ZStack(alignment: .topLeading) {
            Image(uiImage: screenshot)
                .resizable()
                .frame(width: size.width, height: size.height)
            Canvas(renderer: paint)
                .frame(width: size.width, height: size.height)
                .allowsHitTesting(false)
            Color.clear
                .frame(width: size.width, height: size.height)
                .contentShape(Rectangle())
                .gesture(drag(in: size))
        }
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

    private func drag(in size: CGSize) -> some Gesture {
        DragGesture(minimumDistance: 0)
            .onChanged { value in
                let point = Self.unit(value.location, in: size)
                if tool == .crop {
                    moveCrop(start: Self.unit(value.startLocation, in: size), to: point, size: size)
                } else if drawing, let last = marks.indices.last {
                    marks[last] = Self.grow(marks[last], start: Self.unit(value.startLocation, in: size), to: point)
                } else {
                    drawing = true
                    marks.append(tool == .marker ? .marker([point]) : .highlight(CGRect(origin: point, size: .zero)))
                }
            }
            .onEnded { _ in
                if drawing, let last = marks.last, last.tooSmall { marks.removeLast() }
                drawing = false
                cropDrag = nil
            }
    }

    /// Moves the crop's edge or corner the drag started on, each side stopping 5% before the opposite one.
    private func moveCrop(start: CGPoint, to point: CGPoint, size: CGSize) {
        guard let index = marks.lastIndex(where: \.isCrop), case let .crop(box) = marks[index] else { return }
        if cropDrag == nil {
            guard let side = CropDrag.side(near: start, of: box, in: size) else { return }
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

    /// A point of the view as a point of the screenshot, 0 to 1 across and down.
    static func unit(_ point: CGPoint, in size: CGSize) -> CGPoint {
        CGPoint(x: min(1, max(0, point.x / max(size.width, 1))), y: min(1, max(0, point.y / max(size.height, 1))))
    }

    /// The size the screenshot takes in `space`, whole and with its own proportions.
    static func fit(_ image: CGSize, in space: CGSize) -> CGSize {
        guard image.width > 0, image.height > 0 else { return .zero }
        let scale = min(space.width / image.width, space.height / image.height)
        return CGSize(width: image.width * scale, height: image.height * scale)
    }
}
