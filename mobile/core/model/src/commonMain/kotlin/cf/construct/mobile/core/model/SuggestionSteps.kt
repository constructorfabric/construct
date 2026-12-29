package cf.construct.mobile.core.model

/** What a step of a run is: words of the coding agent, a thing it did, or where the person's reply went to it. */
enum class StepKind { TEXT, TOOL, REPLY }

/** One step of a run, with its [number] in the run. A [StepKind.REPLY] has no text. */
data class SuggestionStep(
    val number: Int,
    val kind: StepKind,
    val text: String = "",
)

/** The most steps held of a run: as many as the computer keeps. */
const val MAX_STEPS = 200

/**
 * What the run of a suggestion has done so far, as the computer tells it: whether it is [running] now, the [session]
 * of the coding agent the steps are of, and the number of the [last] one, to ask what came after it. The text is the
 * person's own work: it is shown, never logged and never kept in the copy.
 */
data class SuggestionSteps(
    val running: Boolean,
    val session: String = "",
    val last: Int = 0,
    val entries: List<SuggestionStep> = emptyList(),
) {
    /** These steps and those of [next], which was asked after them. Another run starts over with its own. */
    fun then(next: SuggestionSteps): SuggestionSteps =
        if (next.session != session || next.last < last) {
            next
        } else {
            val seen = entries.lastOrNull()?.number ?: 0
            next.copy(entries = (entries + next.entries.filter { it.number > seen }).takeLast(MAX_STEPS))
        }
}
