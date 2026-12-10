package cf.construct.mobile.android

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.NoSuggestionActs
import cf.construct.mobile.core.construct.SuggestionActs
import cf.construct.mobile.feature.suggestions.SuggestionsHolder

/** Keeps the Suggestions holder across a turn of the screen. [acts] is what its buttons ask the computer to do. */
internal class SuggestionsViewModel(
    construct: Construct,
    acts: SuggestionActs = NoSuggestionActs,
) : ViewModel() {
    val holder = SuggestionsHolder(construct, viewModelScope, acts)
}
