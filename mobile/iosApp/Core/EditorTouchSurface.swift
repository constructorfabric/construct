import SwiftUI
import UIKit

/// What one finger does on the screenshot in the editor: it starts, moves and lifts, or a second finger takes the
/// touch over for a pinch or a pan.
enum EditorStroke: Equatable {
    case began(CGPoint)
    case moved(CGPoint)
    case ended
    case cancelled
}

/// The surface over the screenshot in the editor. One finger draws (`stroke`, in points of the surface); two fingers
/// pinch to zoom (`pinch`, the change since the last call and the point between the fingers) and move the screenshot
/// (`pan`, the change since the last call). A second finger cancels the stroke the first one started.
struct EditorTouchSurface: UIViewRepresentable {
    let stroke: (EditorStroke) -> Void
    let pinch: (CGFloat, CGPoint) -> Void
    let pan: (CGSize) -> Void

    func makeUIView(context: Context) -> TouchView {
        let view = TouchView()
        view.surface = self
        return view
    }

    func updateUIView(_ view: TouchView, context: Context) {
        view.surface = self
    }

    final class TouchView: UIView, UIGestureRecognizerDelegate {
        var surface: EditorTouchSurface?
        private var drawing = false
        private let draw = UIPanGestureRecognizer()
        private let zoom = UIPinchGestureRecognizer()
        private let move = UIPanGestureRecognizer()

        override init(frame: CGRect) {
            super.init(frame: frame)
            backgroundColor = .clear
            isMultipleTouchEnabled = true
            draw.maximumNumberOfTouches = 1
            draw.addTarget(self, action: #selector(drew(_:)))
            zoom.addTarget(self, action: #selector(pinched(_:)))
            move.minimumNumberOfTouches = 2
            move.addTarget(self, action: #selector(panned(_:)))
            for recognizer in [draw, zoom, move] as [UIGestureRecognizer] {
                recognizer.delegate = self
                addGestureRecognizer(recognizer)
            }
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { nil }

        @objc private func drew(_ recognizer: UIPanGestureRecognizer) {
            let location = recognizer.location(in: self)
            switch recognizer.state {
            case .began:
                // The pan begins once the finger has moved a little: the stroke starts where it went down.
                let moved = recognizer.translation(in: self)
                drawing = true
                surface?.stroke(.began(CGPoint(x: location.x - moved.x, y: location.y - moved.y)))
                surface?.stroke(.moved(location))
            case .changed:
                if drawing { surface?.stroke(.moved(location)) }
            case .ended:
                if drawing { surface?.stroke(.ended) }
                drawing = false
            default:
                cancelStroke()
            }
        }

        private func cancelStroke() {
            guard drawing else { return }
            drawing = false
            surface?.stroke(.cancelled)
        }

        @objc private func pinched(_ recognizer: UIPinchGestureRecognizer) {
            cancelStroke()
            guard recognizer.state == .changed || recognizer.state == .began else { return }
            surface?.pinch(recognizer.scale, recognizer.location(in: self))
            recognizer.scale = 1
        }

        @objc private func panned(_ recognizer: UIPanGestureRecognizer) {
            cancelStroke()
            guard recognizer.state == .changed || recognizer.state == .began else { return }
            let moved = recognizer.translation(in: self)
            surface?.pan(CGSize(width: moved.x, height: moved.y))
            recognizer.setTranslation(.zero, in: self)
        }

        /// The pinch and the two-finger pan go together; the one-finger stroke goes alone.
        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                               shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
            gestureRecognizer !== draw && other !== draw && other.view === self
        }

        /// A gesture of the sheet round the editor, such as its drag to close, waits until the stroke fails.
        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                               shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
            other.view !== self
        }
    }
}
