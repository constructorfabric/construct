package cf.construct.mobile.android

import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.LifecycleStartEffect
import cf.construct.mobile.feature.suggestions.StepsState
import cf.construct.mobile.feature.suggestions.SuggestionsState

/**
 * The Suggestions page, one step down from the chat: whether it is [open], what it [state] shows and
 * the [steps] of the run of its card, what the Back arrow
 * does ([back]: a card goes back to the list, the list goes back to the chat) and how a press on the lightbulb opens
 * it ([show]).
 */
internal class SuggestionsPage(
    val state: SuggestionsState,
    val steps: StepsState,
    val open: Boolean,
    val back: () -> Unit,
    val show: () -> Unit,
)

/**
 * The page is open only on the Chat tab and not over the history of chats. The system Back is handled here, so the
 * route needs no more than [SuggestionsPage.back] for its arrow.
 */
@Composable
internal fun rememberSuggestionsPage(
    suggestions: SuggestionsViewModel,
    onChat: Boolean,
    inHistory: Boolean,
): SuggestionsPage {
    val state by suggestions.holder.state.collectAsState()
    val steps by suggestions.steps.state.collectAsState()
    var chosen by rememberSaveable { mutableStateOf(false) }
    val open = onChat && chosen && !inHistory
    val inCard = open && state.card != null
    // The run of a card is followed only while the person can see it.
    LifecycleStartEffect(open) {
        suggestions.steps.setOnScreen(open)
        onStopOrDispose { suggestions.steps.setOnScreen(false) }
    }
    BackHandler(enabled = open) { if (inCard) suggestions.holder.closeCard() else chosen = false }
    return SuggestionsPage(
        state = state,
        steps = steps,
        open = open,
        back = { if (inCard) suggestions.holder.closeCard() else chosen = false },
        // Opening the page reads again, so it starts from what the copy holds now and not from an old failure.
        show = {
            chosen = true
            suggestions.holder.refresh()
        },
    )
}
