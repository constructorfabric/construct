package cf.construct.mobile.android

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.StepsReader
import cf.construct.mobile.feature.suggestions.StepsHolder
import cf.construct.mobile.feature.suggestions.SuggestionsHolder

/** Keeps the Suggestions holder, and the one that follows the run of the open card, across a turn of the screen. */
internal class SuggestionsViewModel(
    construct: Construct,
    reader: StepsReader,
) : ViewModel() {
    val holder = SuggestionsHolder(construct, viewModelScope)
    val steps = StepsHolder(construct, reader, holder.state, viewModelScope)
}
