import ConstructShared
import SwiftUI

/// What the buttons of a card are, decided apart from drawing them so that a test can read it: one button for each
/// option Construct can run (the first is the main one), then Close and Dismiss when the card may be settled here. A
/// press waits for the computer, and the buttons are off until it has taken it. Where the computer takes the person's
/// words there is a field for them, which gives way to the words themselves while they wait.
struct SuggestionButtonsLayout: Equatable {
    struct Run: Equatable {
        let id: String
        let label: String
        let tone: DesignButtonTone
    }

    struct Words: Equatable {
        let label: String
        let hint: String
        let placeholder: String
        let canSend: Bool
        /// Set when there are more words than the computer takes.
        let tooLong: String?
    }

    let runs: [Run]
    let settle: Bool
    let enabled: Bool
    /// What the person pressed and the computer has not taken yet, in words; nil when nothing waits.
    let waitingFor: String?
    /// When the computer does it; nil when nothing waits.
    let waitingNote: String?
    /// The person's words that wait; nil when what waits has none.
    let waitingWords: String?
    /// Why the computer refused the last press, in words; nil when it did not.
    let refused: String?
    /// The field for the person's words; nil when the computer takes none now.
    let words: Words?

    init(_ card: SuggestionCard) {
        runs = card.options.enumerated().map { index, option in
            Run(id: option.id, label: option.label, tone: index == 0 ? .filled : .tonal)
        }
        settle = card.canSettle
        enabled = !card.waiting
        waitingFor = card.waiting ? card.waitingFor : nil
        waitingNote = card.waiting ? card.waitingNote : nil
        waitingWords = card.waiting && !card.waitingWords.isEmpty ? card.waitingWords : nil
        refused = card.refused.isEmpty ? nil : card.refused
        words = card.waiting ? nil : card.words.map { words in
            Words(
                label: words.label, hint: words.hint, placeholder: words.placeholder, canSend: card.canSend,
                tooLong: card.tooLong ? card.tooLongText : nil
            )
        }
    }
}

/// The buttons at the end of a card: what Construct can run ("Do it"), Close and Dismiss. A press is written down on
/// the phone and goes to the computer with the sync it starts, so while one waits the card says what it waits for. A
/// refusal of the computer is shown above the buttons, and the person may press again. The field for the person's words
/// is above the buttons.
struct SuggestionButtons: View {
    let card: SuggestionCard
    let actions: SuggestionsActions
    /// Scrolls the card the buttons are in.
    let scroll: ScrollViewProxy

    var body: some View {
        let layout = SuggestionButtonsLayout(card)
        VStack(spacing: ConstructTheme.Space.small) {
            if let waitingFor = layout.waitingFor {
                DesignAlert(
                    text: "Waiting for the computer: \(waitingFor)",
                    tone: .info,
                    detail: layout.waitingNote,
                    words: layout.waitingWords
                )
                .accessibilityIdentifier("suggestion-waiting")
            }
            if let refused = layout.refused {
                DesignAlert(text: refused, tone: .warning)
                    .accessibilityIdentifier("suggestion-refused")
            }
            if let words = layout.words {
                SuggestionWordsField(words: words, actions: actions, scroll: scroll)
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

/// The field for the person's words, a reply to the run or what to do about the suggestion, with its Send button. It
/// grows with what is written, and the button stays in sight above the keyboard.
private struct SuggestionWordsField: View {
    private static let send = "send"
    let words: SuggestionButtonsLayout.Words
    let actions: SuggestionsActions
    /// Scrolls the card.
    let scroll: ScrollViewProxy
    @FocusState private var writing: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
            Text(words.label)
                .font(.system(size: ConstructTheme.TextSize.secondary, weight: .medium))
                .foregroundColor(ConstructTheme.color(.foreground))
                // The field says it itself.
                .accessibilityHidden(true)
            TextField(words.placeholder, text: Binding(get: actions.draft, set: actions.edit), axis: .vertical)
                .lineLimit(1...8)
                .focused($writing)
                .font(.system(size: ConstructTheme.TextSize.body))
                .foregroundColor(ConstructTheme.color(.foreground))
                .padding(ConstructTheme.Space.medium)
                .frame(minHeight: ConstructTheme.ControlSize.touch, alignment: .leading)
                .background(ConstructTheme.color(.card))
                .clipShape(RoundedRectangle(cornerRadius: ConstructTheme.Radius.small))
                .overlay {
                    RoundedRectangle(cornerRadius: ConstructTheme.Radius.small)
                        .strokeBorder(ConstructTheme.color(.border), lineWidth: ConstructTheme.ControlSize.stroke)
                        .allowsHitTesting(false)
                }
                .accessibilityLabel(words.label)
                .accessibilityHint(words.hint)
                .accessibilityIdentifier("suggestion-words")
            Text(words.hint)
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .foregroundColor(ConstructTheme.color(.mutedForeground))
                .accessibilityHidden(true)
            if let tooLong = words.tooLong {
                Text(tooLong)
                    .font(.system(size: ConstructTheme.TextSize.secondary))
                    .foregroundColor(ConstructTheme.color(.destructive))
                    .accessibilityIdentifier("suggestion-words-too-long")
            }
            Button("Send", action: actions.sendWords)
                .buttonStyle(DesignButtonStyle(tone: .filled))
                .disabled(!words.canSend)
                .accessibilityIdentifier("suggestion-send")
                .id(Self.send)
        }
        // The card has its new height only once the keyboard is there.
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardDidShowNotification)) { _ in
            showSend()
        }
        .onChange(of: actions.draft()) { _ in showSend() }
    }

    private func showSend() {
        if writing { withAnimation { scroll.scrollTo(Self.send) } }
    }
}
