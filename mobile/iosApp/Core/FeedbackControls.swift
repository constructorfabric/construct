import SwiftUI

/// The sizes of the feedback window, from the desktop design.
enum FeedbackLayout {
    static let padding: CGFloat = 20
    static let gap: CGFloat = 12
    static let control: CGFloat = 36
    static let textHeight: CGFloat = 120
    static let thumbnail: CGFloat = 64
    static let indent: CGFloat = 28
    static let check: CGFloat = 18
    static let checkRadius: CGFloat = 4
    static let checkMark: CGFloat = 11
    static let dash: [CGFloat] = [4, 3]
}

/// The hairline the design draws above the window's footer.
struct FeedbackRule: View {
    var body: some View {
        Rectangle().fill(ConstructTheme.color(.border)).frame(height: ConstructTheme.ControlSize.stroke)
    }
}

/// The thin border the design draws round a field or a box, red for a field that is not right.
struct FeedbackOutline: View {
    var radius = ConstructTheme.Radius.small
    var dashed = false
    var error = false

    var body: some View {
        RoundedRectangle(cornerRadius: radius)
            .stroke(
                ConstructTheme.color(error ? .destructive : .border),
                style: StrokeStyle(
                    lineWidth: ConstructTheme.ControlSize.stroke, dash: dashed ? FeedbackLayout.dash : []
                )
            )
    }
}

/// The square box of the design's checkbox, with a check when on.
struct FeedbackCheckbox: View {
    let isOn: Bool

    var body: some View {
        RoundedRectangle(cornerRadius: FeedbackLayout.checkRadius)
            .fill(isOn ? ConstructTheme.color(.primary) : ConstructTheme.color(.background))
            .overlay(RoundedRectangle(cornerRadius: FeedbackLayout.checkRadius)
                .stroke(isOn ? ConstructTheme.color(.primary) : ConstructTheme.color(.border),
                        lineWidth: ConstructTheme.ControlSize.stroke))
            .overlay(Image(systemName: "checkmark")
                .font(.system(size: FeedbackLayout.checkMark, weight: .bold))
                .foregroundColor(ConstructTheme.color(.primaryForeground))
                .opacity(isOn ? 1 : 0))
            .frame(width: FeedbackLayout.check, height: FeedbackLayout.check)
            .accessibilityHidden(true)
    }
}

/// A small icon button with a name for VoiceOver.
struct FeedbackIconButton: View {
    let icon: String
    let label: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.system(size: ConstructTheme.TextSize.secondary, weight: .medium))
                .foregroundColor(ConstructTheme.color(.mutedForeground))
                .frame(width: FeedbackLayout.control, height: FeedbackLayout.control)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }
}

/// The design's buttons: a filled primary one, a ghost one with no frame, and an outlined one that shows when it is
/// pressed in.
struct FeedbackButtonStyle: ButtonStyle {
    enum Kind { case primary, ghost, outline }
    let kind: Kind
    var pressed = false
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: ConstructTheme.TextSize.secondary, weight: .medium))
            .foregroundColor(foreground)
            .padding(.horizontal, ConstructTheme.Space.medium)
            .frame(minHeight: FeedbackLayout.control)
            .background(background(configuration.isPressed))
            .clipShape(RoundedRectangle(cornerRadius: ConstructTheme.Radius.small))
            .overlay {
                if kind == .outline {
                    RoundedRectangle(cornerRadius: ConstructTheme.Radius.small)
                        .stroke(ConstructTheme.color(pressed ? .primary : .border),
                                lineWidth: ConstructTheme.ControlSize.stroke)
                }
            }
            .opacity(enabled ? 1 : 0.42)
    }

    private var foreground: Color {
        switch kind {
        case .primary: ConstructTheme.color(.primaryForeground)
        case .ghost: ConstructTheme.color(.foreground)
        case .outline: ConstructTheme.color(pressed ? .primary : .foreground)
        }
    }

    private func background(_ down: Bool) -> Color {
        switch kind {
        case .primary: ConstructTheme.color(down ? .primaryHover : .primary)
        case .ghost: down ? ConstructTheme.color(.muted) : .clear
        case .outline: pressed ? ConstructTheme.color(.selectionSubtle) : (down ? ConstructTheme.color(.muted) : .clear)
        }
    }
}
