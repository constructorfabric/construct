package cf.construct.mobile.feature.suggestions

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.NoSuggestionActs
import cf.construct.mobile.core.construct.Settle
import cf.construct.mobile.core.construct.SuggestionActs
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionGroup
import cf.construct.mobile.core.model.inGroup
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.datetime.TimeZone
import kotlin.time.Clock
import kotlin.time.Instant

/**
 * Turns the suggestions the phone holds into one [SuggestionsState]: the three lists with their counts, the list the
 * person chose, and the card they opened. It reads only [construct], which is the phone's copy, and never asks the
 * computer, so it works with the computer off. It is plain common Kotlin with no Android type.
 *
 * What the buttons of a card do goes through [acts], which asks the computer: [choose] runs an option (or dismisses),
 * [close] closes a finished suggestion. Each shows its result by itself, as the copy changes with the computer's
 * answer, and a refusal shows as [SuggestionsState.actionFailure] on the card. While a call is going the buttons wait.
 *
 * The copy is watched, so a sync shows by itself: a suggestion the computer closed moves to Done, one it dismissed
 * leaves the lists, and a card open on a suggestion that left closes by itself. A read that fails keeps the last lists
 * on screen, and they go on answering the person's choices. Call [refresh] and run [scope] on one thread, the main
 * one, as the other holders: a refresh starts the watch again, which words the times again for the time now, and
 * drops the one before it.
 *
 * @param now the time, for "2 h ago".
 * @param zone the time zone of the phone, for "Yesterday".
 * @param acts what the buttons of a card ask the computer to do; the default offers nothing.
 */
class SuggestionsHolder(
    private val construct: Construct,
    private val scope: CoroutineScope,
    private val now: () -> Instant,
    private val zone: () -> TimeZone,
    private val acts: SuggestionActs = NoSuggestionActs,
) {
    /** For Swift, which sees no default arguments: the clock and the time zone of the phone. */
    constructor(
        construct: Construct,
        scope: CoroutineScope,
    ) : this(construct, scope, { Clock.System.now() }, { TimeZone.currentSystemDefault() })

    /** The same with the calls the buttons of a card make. */
    constructor(
        construct: Construct,
        scope: CoroutineScope,
        acts: SuggestionActs,
    ) : this(construct, scope, { Clock.System.now() }, { TimeZone.currentSystemDefault() }, acts)

    /** What the person chose: which list, and which card (none: the list), and how a call from a button went. */
    private data class Choice(
        val group: SuggestionGroup = SuggestionGroup.NEW,
        val open: String? = null,
        val acting: Boolean = false,
        val failure: String = "",
    )

    /** Everything the state is made of: what the copy holds, what the person chose, and whether the computer takes calls. */
    private data class Seen(
        val read: Outcome<List<Suggestion>>,
        val chosen: Choice,
        val canAct: Boolean,
    )

    private val choice = MutableStateFlow(Choice())
    private val mutableState = MutableStateFlow(SuggestionsState())
    val state: StateFlow<SuggestionsState> = mutableState.asStateFlow()

    /** The suggestions as the copy last gave them, so a choice can be shown without reading again. */
    private var held: List<Suggestion>? = null
    private var watching: Job? = null

    init {
        refresh()
    }

    /**
     * Starts the watch again, to read at once. What is on screen stays while it runs, and a watch still running is
     * dropped.
     */
    fun refresh() {
        watching?.cancel()
        mutableState.update { it.copy(loading = true, failure = null) }
        watching =
            scope.launch {
                combine(construct.suggestions, choice, acts.available, ::Seen).collect { (read, chosen, canAct) ->
                    when (read) {
                        is Outcome.Ok -> {
                            held = read.value
                            show(read.value, chosen, canAct)
                        }

                        // What the copy gave last stays on screen and follows what the person chooses, with the
                        // reason beside it. A first read that failed has nothing to show but its reason.
                        is Outcome.Failed -> {
                            val last = held
                            if (last != null) {
                                show(last, chosen, canAct, read.error)
                            } else {
                                mutableState.update { it.copy(loading = false, failure = read.error) }
                            }
                        }
                    }
                }
            }
    }

    /** Shows one of the three lists, and closes the card. */
    fun showGroup(group: SuggestionGroup) = choice.update { it.copy(group = group, open = null, failure = "") }

    /** Opens the card of a suggestion; one the copy does not hold is ignored. */
    fun open(id: String) {
        if (held?.any { it.id == id } == true) choice.update { it.copy(open = id, failure = "") }
    }

    /** Back from the card to the list. */
    fun closeCard() = choice.update { it.copy(open = null, failure = "") }

    /**
     * Does the option [option] of the open card: Dismiss settles the suggestion, any other option runs it on the
     * computer. A press while a call is going, or with no card open, does nothing.
     */
    fun choose(option: String) {
        if (option == DISMISS_OPTION) {
            act(DISMISS_FAILED) { acts.settle(it, Settle.DISMISS) }
        } else {
            act(ACTION_FAILED) { acts.run(it, option) }
        }
    }

    /** Closes the open card's suggestion, which a finished run left open. */
    fun close() = act(ACTION_FAILED) { acts.settle(it, Settle.CLOSE) }

    /** Makes one call for the open card. The copy shows its result; a refusal shows as the reason after [failed]. */
    private fun act(
        failed: String,
        call: suspend (String) -> Outcome<Unit>,
    ) {
        val current = choice.value
        val id = current.open ?: return
        if (current.acting) return
        choice.update { it.copy(acting = true, failure = "") }
        scope.launch {
            val outcome = call(id)
            val failure = if (outcome is Outcome.Failed) failed + outcome.error else ""
            // The person may have left the card while the call went; the reason is for the card they asked on.
            choice.update { it.copy(acting = false, failure = if (it.open == id) failure else "") }
        }
    }

    private fun dropOpen(id: String) = choice.update { if (it.open == id) it.copy(open = null) else it }

    private fun show(
        suggestions: List<Suggestion>,
        chosen: Choice,
        canAct: Boolean,
        failure: String? = null,
    ) {
        val at = now()
        val where = zone()
        val opened = chosen.open?.let { id -> suggestions.firstOrNull { it.id == id } }
        // A card whose suggestion has left the copy is not kept open: the list shows again.
        if (chosen.open != null && opened == null) dropOpen(chosen.open)
        mutableState.value =
            SuggestionsState(
                loading = false,
                failure = failure,
                read = true,
                group = chosen.group,
                rows = suggestions.inGroup(chosen.group).map { rowOf(it, at, where) },
                newCount = suggestions.count { it.group == SuggestionGroup.NEW },
                inProgressCount = suggestions.count { it.group == SuggestionGroup.IN_PROGRESS },
                doneCount = suggestions.count { it.group == SuggestionGroup.DONE },
                card = opened?.let { cardOf(it, at, where) },
                canAct = canAct,
                acting = chosen.acting,
                actionFailure = if (opened != null) chosen.failure else "",
            )
    }
}
