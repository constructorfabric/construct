import ConstructShared
import SwiftUI

/// What the person can do on the Suggestions page, so that the screens need no state holder.
struct SuggestionsActions {
    let refresh: () -> Void
    let showGroup: (SuggestionGroup) -> Void
    let open: (String) -> Void
    let closeCard: () -> Void
    /// A press on one of the card's options ("Do it"), on Close and on Dismiss: each is written down on the phone
    /// and starts a sync, which takes it to the computer; with no computer in reach it goes at a later one.
    let run: (String) -> Void
    let closeSuggestion: () -> Void
    let dismissSuggestion: () -> Void
    /// The words in the card's field: what they are now, a change of them, and Send, which is a press as the others.
    let draft: () -> String
    let edit: (String) -> Void
    let sendWords: () -> Void
}

/// Owns the holder of the Suggestions page, the one that follows the run of the open card, and the scope they run in,
/// and closes the scope with the page. The page reads only the copy on the phone, so it works with the computer off,
/// and a press is written into that copy for the next sync to take. A sync that changes the copy shows by itself, and
/// `refresh()` starts the watch again, which words the times again for the time now.
@MainActor
final class SuggestionsModel: ObservableObject {
    let state: FlowState<SuggestionsState>
    let steps: FlowState<StepsState>
    private let holder: SuggestionsHolder
    private let follower: StepsHolder
    private let scope = UiScope()

    init(construct: Construct, reader: StepsReader) {
        holder = SuggestionsHolder(construct: construct, scope: scope)
        state = FlowState(holder.state)
        follower = StepsHolder(construct: construct, reader: reader, cards: holder.state, scope: scope)
        steps = FlowState(follower.state)
    }

    /// What to do when a press was written down on the phone: the app syncs, so that it goes now if it can.
    func onActed(_ action: @escaping () -> Void) {
        holder.onActed = action
    }

    /// What to do when a sync can bring news of the open card: its run has ended and the phone's copy does not have the
    /// final message yet, or the computer is adding it as the person's item.
    func onNews(_ action: @escaping () -> Void) {
        follower.onNews = action
    }

    /// Whether the page is what the person sees: the run of a card is followed only then.
    func setOnScreen(_ shown: Bool) {
        follower.setOnScreen(shown: shown)
    }

    var actions: SuggestionsActions {
        SuggestionsActions(
            refresh: holder.refresh,
            showGroup: holder.showGroup,
            open: holder.open,
            closeCard: holder.closeCard,
            run: holder.run,
            closeSuggestion: holder.close,
            dismissSuggestion: holder.dismiss,
            draft: { [holder] in holder.state.value.card?.draft ?? "" },
            edit: holder.edit,
            sendWords: holder.sendWords
        )
    }

    deinit {
        scope.close()
    }
}
