import SwiftUI

/// How a button of the design looks: the filled one is the main thing to do, the tonal one is another thing to do, and
/// the outlined and the ghost one are the quieter ways out.
enum DesignButtonTone {
    case filled, tonal, outline, ghost
}

/// A button of the design as wide as its column and as high as a finger needs. A button that is off is drawn paler.
struct DesignButtonStyle: ButtonStyle {
    let tone: DesignButtonTone
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: ConstructTheme.TextSize.body, weight: .medium))
            .foregroundColor(ink)
            .frame(maxWidth: .infinity, minHeight: ConstructTheme.ControlSize.touch)
            .background(fill(pressed: configuration.isPressed))
            .clipShape(RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium))
            .overlay {
                if tone == .outline {
                    RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium)
                        .stroke(ConstructTheme.color(.border), lineWidth: ConstructTheme.ControlSize.stroke)
                }
            }
            // The whole button takes the tap: one with no fill would take it only on its word.
            .contentShape(Rectangle())
            .opacity(enabled ? 1 : ConstructTheme.Loading.dimmed)
    }

    private var ink: Color {
        switch tone {
        case .filled: ConstructTheme.color(.primaryForeground)
        case .tonal: ConstructTheme.design(.primaryText)
        case .outline, .ghost: ConstructTheme.color(.foreground)
        }
    }

    private func fill(pressed: Bool) -> Color {
        switch tone {
        case .filled: ConstructTheme.color(pressed ? .primaryHover : .primary)
        case .tonal: ConstructTheme.design(.primarySoft).opacity(pressed ? 0.7 : 1)
        case .outline, .ghost: pressed ? ConstructTheme.color(.muted) : .clear
        }
    }
}
