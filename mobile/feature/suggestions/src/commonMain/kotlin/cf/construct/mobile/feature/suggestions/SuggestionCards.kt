package cf.construct.mobile.feature.suggestions

import cf.construct.mobile.core.model.LOGGED_ALL
import cf.construct.mobile.core.model.RunStatus
import cf.construct.mobile.core.model.STATE_OPEN
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionGroup
import kotlinx.datetime.TimeZone
import kotlin.time.Instant

/** The row of a suggestion in the list: the words of the computer's page, for the time [now]. */
internal fun rowOf(
    suggestion: Suggestion,
    now: Instant,
    zone: TimeZone,
): SuggestionRow {
    val working = suggestion.group == SuggestionGroup.IN_PROGRESS
    return SuggestionRow(
        id = suggestion.id,
        title = suggestion.what,
        where = whereText(suggestion, now, zone, onCard = false),
        note = if (working) RowNote.WORKING else loggedNote(suggestion),
        latest = if (working) suggestion.run?.message.orEmpty() else "",
    )
}

/** The card of a suggestion, with all its lines worded; a part the suggestion does not have is empty. */
internal fun cardOf(
    suggestion: Suggestion,
    now: Instant,
    zone: TimeZone,
): SuggestionCard {
    val group = suggestion.group
    val run = suggestion.run
    val note = loggedNote(suggestion)
    val lines = timeLinesOf(suggestion)
    return SuggestionCard(
        id = suggestion.id,
        title = suggestion.what,
        byline = bylineText(suggestion),
        group = group,
        summary = suggestion.line,
        where = whereText(suggestion, now, zone, onCard = true),
        quote = suggestion.quote,
        linked = suggestion.links.map { it.name },
        known = knownOf(suggestion),
        timeNote = if (lines.isEmpty()) "" else timeNoteText(group),
        timeLines = lines.map(::plannedLine),
        note = if (group == SuggestionGroup.IN_PROGRESS) RowNote.WORKING else note,
        problem =
            if (group == SuggestionGroup.NEW && run?.status == RunStatus.FAILED) {
                "The last run failed: ${run.message}"
            } else {
                ""
            },
        answer = if (run?.status == RunStatus.DONE) run.message else "",
        working = if (group == SuggestionGroup.IN_PROGRESS) run?.message.orEmpty() else "",
        skills = if (run?.status == RunStatus.DONE) run.skills else emptyList(),
        options =
            if (group == SuggestionGroup.NEW) {
                suggestion.choices.map { SuggestionOption(it.id, it.label, it.does) }
            } else {
                emptyList()
            },
        cut = suggestion.cut,
        closable = suggestion.state == STATE_OPEN && run?.status == RunStatus.DONE,
    )
}

/**
 * The lines Log my time would add: for a new card what a run would be asked now, for a done one that did not log all
 * of it what no report says is in the tracker. Any other card has none.
 */
private fun timeLinesOf(suggestion: Suggestion) =
    when {
        suggestion.group == SuggestionGroup.NEW -> suggestion.pending
        suggestion.group == SuggestionGroup.DONE && suggestion.logged != LOGGED_ALL -> suggestion.pending
        else -> emptyList()
    }

private fun timeNoteText(group: SuggestionGroup): String =
    if (group == SuggestionGroup.DONE) {
        "No report says these lines are in your tracker."
    } else {
        "A press adds these lines, as the Time tracker stood at the last look. It counts again when it runs."
    }

/** What the computer knows about the work: the task, then the facts the suggestion was made from. */
private fun knownOf(suggestion: Suggestion): List<SuggestionKnown> =
    listOfNotNull(suggestion.task?.let { SuggestionKnown("Task", it.id) }) +
        suggestion.facts.map { SuggestionKnown(it.kind, it.name) }
