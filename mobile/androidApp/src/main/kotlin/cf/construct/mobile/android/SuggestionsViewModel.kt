package cf.construct.mobile.android

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.feature.suggestions.SuggestionsHolder

/** Keeps the Suggestions holder across a turn of the screen. */
internal class SuggestionsViewModel(
    construct: Construct,
) : ViewModel() {
    val holder = SuggestionsHolder(construct, viewModelScope)
}
