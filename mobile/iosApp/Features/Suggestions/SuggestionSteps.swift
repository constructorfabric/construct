import ConstructShared
import SwiftUI

/// What a card in progress says: that Construct is working on it, and what it has done so far, the last step at the
/// end. The earlier steps of a long run are behind a button above the others. A computer that does not tell leaves
/// only the note.
struct SuggestionSteps: View {
    let steps: StepsState
    @State private var all = false

    var body: some View {
        DesignAlert(text: "Construct is working on it.", tone: .info, detail: steps.hint)
        if steps.told {
            VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
                SectionLabel("What Construct is doing")
                DesignCard {
                    VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
                        more
                        if steps.starting { line("Starting up…", size: ConstructTheme.TextSize.secondary) }
                        ForEach(steps.shown(all: all), id: \.number) { step($0) }
                    }
                    .padding(ConstructTheme.Space.large)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }

    @ViewBuilder private var more: some View {
        let text = steps.moreText(all: all)
        if !text.isEmpty {
            Button(text) { all.toggle() }
                .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.linkForeground))
                .frame(minHeight: ConstructTheme.ControlSize.touch)
                .accessibilityIdentifier("suggestion-steps-more")
        }
    }

    /// The words of the coding agent stand out from the lines of what it did, and the person's reply from both.
    @ViewBuilder private func step(_ step: StepLine) -> some View {
        switch step.kind {
        case .text: line(step.text, color: .foreground)
        case .tool: line(step.text, size: ConstructTheme.TextSize.secondary)
        case .reply: line(step.text, size: ConstructTheme.TextSize.secondary, weight: .semibold, color: .foreground)
        }
    }

    private func line(
        _ text: String,
        size: CGFloat = ConstructTheme.TextSize.body,
        weight: Font.Weight = .regular,
        color: ColorRole = .mutedForeground
    ) -> some View {
        Text(text)
            .font(.system(size: size, weight: weight))
            .foregroundColor(ConstructTheme.color(color))
    }
}
