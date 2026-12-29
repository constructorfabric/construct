package cf.construct.mobile.feature.suggestions

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.StepsReader
import cf.construct.mobile.core.model.StepKind
import cf.construct.mobile.core.model.SuggestionStep
import cf.construct.mobile.core.model.SuggestionSteps
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds

/** One step of a run, worded for the card. */
data class StepLine(
    val number: Int,
    val kind: StepKind,
    val text: String,
)

/** What the run of the open [card] has done so far; [told] once the computer has answered for it. */
data class StepsState(
    val card: String = "",
    val told: Boolean = false,
    val lines: List<StepLine> = emptyList(),
) {
    /** The steps for the card [id]: none when these are of another one. */
    fun of(id: String): StepsState = if (id == card) this else StepsState()

    /** What the card says under "Construct is working on it.", in the words of the computer's page. */
    val hint: String
        get() = if (told) "What it does shows below, step by step." else "This page updates when the run ends."

    /** True when the run goes and has done nothing yet. */
    val starting: Boolean get() = told && lines.isEmpty()

    /** The steps the card shows: [all] of them, or the last few, so that the card below stays near. */
    fun shown(all: Boolean): List<StepLine> = if (all) lines else lines.takeLast(LAST_STEPS)

    /** The words of the button that shows the earlier steps or hides them again; empty when there are none. */
    fun moreText(all: Boolean): String =
        when {
            lines.size <= LAST_STEPS -> ""
            all -> "Show less"
            else -> "Show earlier steps (${lines.size - LAST_STEPS} more)"
        }
}

/** How many steps a card shows until the person asks for the earlier ones. */
private const val LAST_STEPS = 5

/**
 * Follows the run of the open card: while it goes and the card is on screen, it asks the computer every [interval]
 * what came after the last step it has. The steps are in memory only, and go when the card closes or its run ends.
 * A computer that is out of reach is asked again, and one too old to tell is not asked. While the open card waits to
 * be added as the person's item, it calls for a sync as often.
 *
 * Make it and call it on the main thread, where [scope] runs, as [SuggestionsHolder], whose state [cards] is.
 */
class StepsHolder(
    private val construct: Construct,
    private val reader: StepsReader,
    cards: StateFlow<SuggestionsState>,
    scope: CoroutineScope,
    private val interval: Duration = STEPS_INTERVAL_MILLIS.milliseconds,
) {
    /** For Swift, which sees no default arguments. */
    constructor(
        construct: Construct,
        reader: StepsReader,
        cards: StateFlow<SuggestionsState>,
        scope: CoroutineScope,
    ) : this(construct, reader, cards, scope, STEPS_INTERVAL_MILLIS.milliseconds)

    private val onScreen = MutableStateFlow(false)
    private val mutableState = MutableStateFlow(StepsState())
    val state: StateFlow<StepsState> = mutableState.asStateFlow()

    /**
     * Called when a sync can bring news of the open card now. The computer says that the run has ended and the copy
     * does not have it yet: it is called again with every answer until the copy has it. And while the computer adds the
     * suggestion as the person's item, every [interval], for the phone hears the end only when it asks.
     */
    var onNews: () -> Unit = {}

    init {
        scope.launch {
            cards
                .map { page -> page.card?.takeIf { it.note == RowNote.WORKING }?.id }
                .distinctUntilChanged()
                .collectLatest { card ->
                    mutableState.value = StepsState()
                    if (card != null) follow(card)
                }
        }
        scope.launch {
            combine(onScreen, cards) { shown, page -> shown && page.card?.adding == true }
                .distinctUntilChanged()
                .collectLatest { asks ->
                    while (asks) {
                        delay(interval)
                        onNews()
                    }
                }
        }
    }

    /** Whether the page of the suggestions is what the person sees: it is chosen, and the app is in front. */
    fun setOnScreen(shown: Boolean) {
        onScreen.value = shown
    }

    private suspend fun follow(card: String) {
        var held: SuggestionSteps? = null
        combine(onScreen, construct.stepsTold) { shown, told -> shown && told }
            .distinctUntilChanged()
            .collectLatest { asks ->
                while (asks) {
                    val next = read(card, held)
                    if (next != null) {
                        held = next
                        mutableState.value = StepsState(card, told = true, lines = next.entries.map(::lineOf))
                        if (!next.running) onNews()
                    }
                    delay(interval)
                }
            }
    }

    /** What is [held] and what came after it. Another run than the one held is read from its first step. */
    private suspend fun read(
        card: String,
        held: SuggestionSteps?,
    ): SuggestionSteps? {
        val next = reader.steps(card, held?.last ?: 0)
        val another = held != null && next != null && next.session != held.session
        return if (another) reader.steps(card, 0) else next?.let { held?.then(it) ?: it }
    }
}

private fun lineOf(step: SuggestionStep) =
    StepLine(step.number, step.kind, if (step.kind == StepKind.REPLY) "You asked for changes" else step.text)

/** How often the computer is asked for new steps. */
const val STEPS_INTERVAL_MILLIS = 3_000L
