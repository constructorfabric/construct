package cf.construct.mobile.feature.suggestions

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionAct
import cf.construct.mobile.core.model.SuggestionGroup
import cf.construct.mobile.core.model.WaitingAct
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
 * The copy is watched, so a sync shows by itself: a suggestion the computer closed moves to Done, one it dismissed
 * leaves the lists, and a card open on a suggestion that left closes by itself. A read that fails keeps the last lists
 * on screen, and they go on answering the person's choices. Call [refresh] and run [scope] on one thread, the main
 * one, as the other holders: a refresh starts the watch again, which words the times again for the time now, and
 * drops the one before it.
 *
 * @param now the time, for "2 h ago".
 * @param zone the time zone of the phone, for "Yesterday".
 */
class SuggestionsHolder(
    private val construct: Construct,
    private val scope: CoroutineScope,
    private val now: () -> Instant,
    private val zone: () -> TimeZone,
) {
    /** For Swift, which sees no default arguments: the clock and the time zone of the phone. */
    constructor(
        construct: Construct,
        scope: CoroutineScope,
    ) : this(construct, scope, { Clock.System.now() }, { TimeZone.currentSystemDefault() })

    private val choice = MutableStateFlow(Choice())
    private val mutableState = MutableStateFlow(SuggestionsState())
    val state: StateFlow<SuggestionsState> = mutableState.asStateFlow()

    /** What the copy last gave, so a choice can be shown when a read fails. */
    private var held: Held? = null

    /** What the person has written on a card and not sent, by the suggestion. In memory only. */
    private val drafts = mutableMapOf<String, String>()

    /** Called after a press is written down, so a sync can send it at once. The app sets it; it may be left alone. */
    var onActed: () -> Unit = {}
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
                combine(
                    construct.suggestions,
                    construct.waitingActs,
                    choice,
                    construct.wordsTaken,
                    construct.itemsTaken,
                ) { read, waiting, chosen, words, items ->
                    // What the copy gave last stays on screen and follows what the person chooses, with the reason
                    // beside it. A failed read of the waiting presses leaves the last ones without a word: they are
                    // only a note on the cards.
                    val list = (read as? Outcome.Ok)?.value ?: held?.suggestions
                    val waits = (waiting as? Outcome.Ok)?.value ?: held?.acts.orEmpty()
                    Triple(list?.let { Held(it, waits, words, items) }, chosen, (read as? Outcome.Failed)?.error)
                }.collect { (given, chosen, failure) ->
                    held = given
                    // A card whose suggestion has left the copy is not kept open: the list shows again.
                    if (given != null && chosen.open != null && given.suggestions.none { it.id == chosen.open }) {
                        choice.update { if (it.open == chosen.open) it.copy(open = null) else it }
                    }
                    // A first read that failed has nothing to show but its reason.
                    mutableState.update {
                        given?.let { stateOf(it, chosen, drafts, now(), zone()) }?.copy(failure = failure)
                            ?: it.copy(loading = false, failure = failure)
                    }
                }
            }
    }

    /** Closes the suggestion of the open card: it is put away, done if a run finished. */
    fun close() = press(SuggestionAct(ActKind.CLOSE))

    /** Dismisses the suggestion of the open card. */
    fun dismiss() = press(SuggestionAct(ActKind.DISMISS))

    /** Runs the option with this id on the suggestion of the open card ("Do it"). */
    fun run(option: String) = press(SuggestionAct(ActKind.RUN, option))

    /** The person changed the words of the open card's field. */
    fun edit(text: String) {
        val card = mutableState.value.card ?: return
        drafts[card.id] = text
        // At once, and not with the next read of the copy: the cursor of the field follows its text.
        mutableState.update { it.copy(card = it.card?.copy(draft = text)) }
    }

    /** Sends the words of the open card's field: a reply to its run, or what to do about it. */
    fun sendWords() {
        val card = mutableState.value.card ?: return
        val words = card.words ?: return
        if (card.canSend) press(SuggestionAct(words.kind, words = card.draft.trim()))
    }

    /**
     * Writes the press down in the copy, where it waits for the computer; the card shows it as waiting at once. A
     * card that already waits takes no second press. A failed write shows its reason and nothing waits.
     */
    private fun press(act: SuggestionAct) {
        val card = mutableState.value.card ?: return
        if (card.waiting) return
        scope.launch {
            // Before the write, which shows the card as waiting; words that were not written are back in the field.
            val draft = if (act.words.isEmpty()) null else drafts.remove(card.id)
            val written = construct.actOnSuggestion(card.id, act)
            if (written is Outcome.Failed && draft != null) drafts.getOrPut(card.id) { draft }
            when (written) {
                is Outcome.Ok -> onActed()
                is Outcome.Failed -> mutableState.update { it.copy(failure = written.error) }
            }
        }
    }

    /** Shows one of the three lists, and closes the card. */
    fun showGroup(group: SuggestionGroup) = choice.update { it.copy(group = group, open = null) }

    /** Opens the card of a suggestion; one the copy does not hold is ignored. */
    fun open(id: String) {
        if (held?.suggestions?.any { it.id == id } == true) choice.update { it.copy(open = id) }
    }

    /** Back from the card to the list. */
    fun closeCard() = choice.update { it.copy(open = null) }
}

/** What the person chose: which list, and which card (none: the list). */
private data class Choice(
    val group: SuggestionGroup = SuggestionGroup.NEW,
    val open: String? = null,
)

/** What the copy gave: the suggestions, the presses that wait, and what the computer takes besides a run. */
private class Held(
    val suggestions: List<Suggestion>,
    val acts: List<WaitingAct>,
    val wordsTaken: Boolean,
    val itemsTaken: Boolean,
)

/** The page for what the copy gave, what the person chose and wrote ([drafts]), and the time. */
private fun stateOf(
    held: Held,
    chosen: Choice,
    drafts: Map<String, String>,
    at: Instant,
    where: TimeZone,
): SuggestionsState {
    val suggestions = held.suggestions
    val actOf = held.acts.associateBy { it.suggestionId }
    val opened = chosen.open?.let { id -> suggestions.firstOrNull { it.id == id } }
    return SuggestionsState(
        loading = false,
        read = true,
        group = chosen.group,
        rows = suggestions.inGroup(chosen.group).map { rowOf(it, at, where, actOf[it.id]) },
        newCount = suggestions.count { it.group == SuggestionGroup.NEW },
        inProgressCount = suggestions.count { it.group == SuggestionGroup.IN_PROGRESS },
        doneCount = suggestions.count { it.group == SuggestionGroup.DONE },
        card =
            opened?.let {
                cardOf(it, at, where, actOf[it.id], CardInput(held.wordsTaken, held.itemsTaken, drafts[it.id]))
            },
    )
}
