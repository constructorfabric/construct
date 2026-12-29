import ConstructShared
import SwiftUI

/// What the buttons of a card are, decided apart from drawing them so that a test can read it: one button for each
/// option Construct can run (the first is the main one), then Close and Dismiss when the card may be settled here. A
/// press waits for the computer, and the buttons are off until it has taken it.
struct SuggestionButtonsLayout: Equatable {
    struct Run: Equatable {
        let id: String
        let label: String
        let tone: DesignButtonTone
    }

    let runs: [Run]
    let settle: Bool
    let enabled: Bool
    /// What the person pressed and the computer has not taken yet, in words; nil when nothing waits.
    let waitingFor: String?
    /// Why the computer refused the last press, in words; nil when it did not.
    let refused: String?

    init(_ card: SuggestionCard) {
        runs = card.options.enumerated().map { index, option in
            Run(id: option.id, label: option.label, tone: index == 0 ? .filled : .tonal)
        }
        settle = card.canSettle
        enabled = !card.waiting
        waitingFor = card.waiting ? card.waitingFor : nil
        refused = card.refused.isEmpty ? nil : card.refused
    }
}

/// The buttons at the end of a card: what Construct can run ("Do it"), Close and Dismiss. A press is written down on
/// the phone and goes to the computer with the sync it starts, so while one waits the card says what it waits for. A
/// refusal of the computer is shown above the buttons, and the person may press again.
struct SuggestionButtons: View {
    let card: SuggestionCard
    let actions: SuggestionsActions

    var body: some View {
        let layout = SuggestionButtonsLayout(card)
        VStack(spacing: ConstructTheme.Space.small) {
            if let waitingFor = layout.waitingFor {
                DesignAlert(
                    text: "Waiting for the computer: \(waitingFor)",
                    tone: .info,
                    detail: "It goes at the next sync, and the computer does it then."
                )
                .accessibilityIdentifier("suggestion-waiting")
            }
            if let refused = layout.refused {
                DesignAlert(text: refused, tone: .warning)
                    .accessibilityIdentifier("suggestion-refused")
            }
            Group {
                ForEach(layout.runs, id: \.id) { run in
                    Button(run.label) { actions.run(run.id) }
                        .buttonStyle(DesignButtonStyle(tone: run.tone))
                        .accessibilityIdentifier("suggestion-run-\(run.id)")
                }
                if layout.settle {
                    Button("Close", action: actions.closeSuggestion)
                        .buttonStyle(DesignButtonStyle(tone: .outline))
                        .accessibilityIdentifier("suggestion-close")
                    Button("Dismiss", action: actions.dismissSuggestion)
                        .buttonStyle(DesignButtonStyle(tone: .ghost))
                        .accessibilityIdentifier("suggestion-dismiss")
                }
            }
            // The buttons alone: VoiceOver would read the note about what waits as dimmed too.
            .disabled(!layout.enabled)
        }
        // The sync says that it is up to date, which would sound as if the press had been done.
        .onChange(of: layout.refused) { refused in
            if let refused { UIAccessibility.post(notification: .announcement, argument: refused) }
        }
    }
}
