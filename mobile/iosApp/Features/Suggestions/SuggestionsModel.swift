import ConstructShared
import SwiftUI

/// What the person can do on the Suggestions page, so that the screens need no state holder.
struct SuggestionsActions {
    let refresh: () -> Void
    let showGroup: (SuggestionGroup) -> Void
    let open: (String) -> Void
    let closeCard: () -> Void
    /// A press on one of the card's options ("Do it"), on Close and on Dismiss: each is written down on the phone
    /// and goes to the computer at the next sync.
    let run: (String) -> Void
    let closeSuggestion: () -> Void
    let dismissSuggestion: () -> Void
}

/// Owns the holder of the Suggestions page and the scope its reads run in, and closes the scope with the page. The
/// page reads only the copy on the phone, so it works with the computer off and changes nothing on the computer; a
/// sync that changes the copy shows by itself, and `refresh()` starts the watch again, which words the times again
/// for the time now.
@MainActor
final class SuggestionsModel: ObservableObject {
    let state: FlowState<SuggestionsState>
    private let holder: SuggestionsHolder
    private let scope = UiScope()

    init(construct: Construct) {
        holder = SuggestionsHolder(construct: construct, scope: scope)
        state = FlowState(holder.state)
    }

    var actions: SuggestionsActions {
        SuggestionsActions(
            refresh: holder.refresh,
            showGroup: holder.showGroup,
            open: holder.open,
            closeCard: holder.closeCard,
            run: holder.run,
            closeSuggestion: holder.close,
            dismissSuggestion: holder.dismiss
        )
    }

    deinit {
        scope.close()
    }
}
