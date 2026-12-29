package cf.construct.mobile.feature.suggestions

import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.LOGGED_ALL
import cf.construct.mobile.core.model.RunStatus
import cf.construct.mobile.core.model.STATE_OPEN
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionAct
import cf.construct.mobile.core.model.SuggestionGroup
import cf.construct.mobile.core.model.WaitingAct
import kotlinx.datetime.TimeZone
import kotlin.time.Instant

/** The row of a suggestion in the list: the words of the computer's page, for the time [now]. */
internal fun rowOf(
    suggestion: Suggestion,
    now: Instant,
    zone: TimeZone,
    act: WaitingAct? = null,
): SuggestionRow {
    val working = suggestion.group == SuggestionGroup.IN_PROGRESS
    return SuggestionRow(
        id = suggestion.id,
        title = suggestion.what,
        where = whereText(suggestion, now, zone, onCard = false),
        note = if (working) RowNote.WORKING else loggedNote(suggestion),
        latest = if (working) suggestion.run?.message.orEmpty() else "",
        waiting = act != null && act.refused == null,
    )
}

/** The card of a suggestion, with all its lines worded; a part the suggestion does not have is empty. */
internal fun cardOf(
    suggestion: Suggestion,
    now: Instant,
    zone: TimeZone,
    act: WaitingAct? = null,
    typed: Typed = Typed(),
): SuggestionCard {
    val group = suggestion.group
    val run = suggestion.run
    val note = loggedNote(suggestion)
    val lines = timeLinesOf(suggestion)
    val waits = act?.takeIf { it.refused == null }?.act
    val refused = act?.takeIf { it.refused != null }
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
        problem = problemText(suggestion),
        answer = if (run?.status == RunStatus.DONE) run.message else "",
        working = if (group == SuggestionGroup.IN_PROGRESS) run?.message.orEmpty() else "",
        skills = if (run?.status == RunStatus.DONE) run.skills else emptyList(),
        options = optionsOf(suggestion),
        cut = suggestion.cut,
        canSettle = suggestion.state == STATE_OPEN && group != SuggestionGroup.IN_PROGRESS,
        waiting = waits != null,
        waitingFor = waits?.let { waitingText(it, suggestion) }.orEmpty(),
        waitingWords = waits?.words.orEmpty(),
        refused = refused?.refused?.let(::refusalText).orEmpty(),
        words = if (typed.taken) wordsOf(suggestion) else null,
        draft = typed.draft ?: refused?.act?.words.orEmpty(),
    )
}

/** What Construct can do on a press here, for a new suggestion; any other has nothing to run. */
private fun optionsOf(suggestion: Suggestion): List<SuggestionOption> =
    suggestion.choices
        .filter { suggestion.group == SuggestionGroup.NEW && it.id !in NOT_RUN_ON_PHONE }
        .map { SuggestionOption(it.id, it.label, it.does) }

/** What the card says about the person's words: whether the computer takes any, and what is written and not sent. */
internal class Typed(
    val taken: Boolean = false,
    val draft: String? = null,
)

private fun problemText(suggestion: Suggestion): String {
    val run = suggestion.run
    return when {
        suggestion.group == SuggestionGroup.NEW && run?.status == RunStatus.FAILED -> {
            "The last run failed: ${run.message}"
        }

        run?.status == RunStatus.DONE && run.replyFailed.isNotEmpty() -> {
            "Your last message did not go through: ${run.replyFailed}"
        }

        else -> {
            ""
        }
    }
}

/** The field of the card in the words of the computer's page; null when the suggestion takes none. */
private fun wordsOf(suggestion: Suggestion): SuggestionWords? =
    when {
        suggestion.takesReply -> {
            SuggestionWords(
                ActKind.REPLY,
                label = "Tell Construct what to change",
                hint =
                    if (suggestion.run?.status == RunStatus.FAILED) {
                        "The run stopped before it was done. Say what to change and Construct picks it up from " +
                            "there, in the same session."
                    } else {
                        "Construct carries on in the same session, with everything it did so far."
                    },
                placeholder = "Say what should be different",
            )
        }

        suggestion.takesInstruction -> {
            SuggestionWords(
                ActKind.INSTRUCT,
                label = "Tell Construct what to do",
                hint =
                    "Construct has no action for this one. Say what to do and it does it with your coding agent.",
                placeholder = "Say what to do about this",
            )
        }

        else -> {
            null
        }
    }

/** The options the phone does not run: the others are run by the computer as its own page runs them. */
private val NOT_RUN_ON_PHONE = setOf("add_item", "dismiss", "instruct")

/** What the person's press waits for, in words. */
internal fun waitingText(
    act: SuggestionAct,
    suggestion: Suggestion,
): String =
    when (act.kind) {
        ActKind.CLOSE -> "Close"
        ActKind.DISMISS -> "Dismiss"
        ActKind.INSTRUCT, ActKind.REPLY -> "Your message"
        ActKind.RUN -> suggestion.choices.firstOrNull { it.id == act.option }?.label ?: "Run"
    }

/** The computer's refusal in plain words. A reason the phone has no word for is not shown as it came. */
internal fun refusalText(reason: String): String =
    when (reason) {
        "suggestions unavailable" -> "Construct cannot run suggestions on the computer now."
        "finished" -> "This suggestion has a final message already."
        "no run" -> "The computer cannot run that option."
        "busy" -> "Construct is working on this one already. Send your message when it has ended."
        "no open suggestion" -> "This suggestion is closed on the computer."
        "has option" -> "Construct can run an option for this one now. Use its button."
        "no run to reply to" -> "There is no run to go on with."
        "reply elsewhere" -> "A newer suggestion covers the same time. Reply to that one."
        "no folder" -> "The computer has no folder to run it in."
        else -> "The computer did not take it."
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
