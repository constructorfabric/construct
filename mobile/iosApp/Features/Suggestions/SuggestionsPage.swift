import ConstructShared
import SwiftUI

/// The Suggestions page, one step below the chat: the lists, and one step further the card of the suggestion that was
/// opened. The Back arrow, or a swipe, closes the card first and then the page.
struct SuggestionsPage: View {
    @ObservedObject var state: FlowState<SuggestionsState>
    @ObservedObject var steps: FlowState<StepsState>
    let actions: SuggestionsActions

    var body: some View {
        SuggestionsScreen(state: state, actions: actions)
            .navigationTitle("Suggestions")
            .navigationBarTitleDisplayMode(.inline)
            .navigationDestination(isPresented: Binding(
                get: { state.value.card != nil },
                set: { if !$0 { actions.closeCard() } }
            )) {
                if let card = state.value.card {
                    SuggestionCardScreen(
                        card: card, steps: steps.value.of(id: card.id), failure: state.value.failure, actions: actions
                    )
                        .navigationTitle("Suggestion")
                        .navigationBarTitleDisplayMode(.inline)
                }
            }
    }
}

/// The lightbulb in the bar over a chat that opens the suggestions. A count of the new ones sits beside it; VoiceOver
/// hears it in the name of the button.
struct SuggestionsButton: View {
    @ObservedObject var state: FlowState<SuggestionsState>
    let action: () -> Void

    /// The count is shown up to this number and then as "9+".
    private static let mostShown = 9

    var body: some View {
        let newCount = Int(state.value.newCount)
        Button(action: action) {
            // The count sits beside the lightbulb: the bar is a capsule that cuts off what is drawn over its edge.
            HStack(spacing: ConstructTheme.Space.extraSmall) {
                FeatureIcon("ChatSuggestions")
                if newCount > 0 {
                    DesignBadge(text: Self.shown(newCount), tone: .primary, compact: true)
                        .accessibilityHidden(true)
                }
            }
        }
        .accessibilityLabel(newCount > 0 ? "Suggestions, \(newCount) new" : "Suggestions")
        .accessibilityIdentifier("suggestions-button")
    }

    static func shown(_ count: Int) -> String {
        count > mostShown ? "\(mostShown)+" : String(count)
    }
}
