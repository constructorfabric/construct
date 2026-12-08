package cf.construct.mobile.feature.suggestions

import cf.construct.mobile.core.model.LOGGED_ALL
import cf.construct.mobile.core.model.LOGGED_NOTHING
import cf.construct.mobile.core.model.LOGGED_PARTLY
import cf.construct.mobile.core.model.LOGGED_UNKNOWN
import cf.construct.mobile.core.model.RunStatus
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionAsk
import cf.construct.mobile.core.model.SuggestionGroup
import cf.construct.mobile.core.model.SuggestionPending
import kotlinx.datetime.TimeZone
import kotlinx.datetime.daysUntil
import kotlinx.datetime.number
import kotlinx.datetime.toLocalDateTime
import kotlin.time.Instant

private const val TIME_TRACKER_SOURCE = "time-tracker"
private const val MINUTES_PER_HOUR = 60
private const val HOURS_PER_DAY = 24
private const val DAYS_PER_WEEK = 7
private const val TWO_WEEKS = 14
private const val TWO_MONTHS = 60

private val connectorNames =
    mapOf(
        "claude-code" to "Claude Code",
        "codex" to "Codex",
        "chatgpt" to "ChatGPT",
        "claude-app" to "Claude",
        "screen-text" to "Window text",
        "chat" to "Chat",
        TIME_TRACKER_SOURCE to "Time tracker",
    )

private val monthNames = listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")

/** A tool's name for people; one the phone has no name for is shown as the computer sent it. */
internal fun connectorName(name: String): String = connectorNames[name] ?: name

/** How long ago [time] was, in the short words of the computer's page: "2 h ago", "Yesterday", "Last week". */
internal fun agoText(
    time: Instant,
    now: Instant,
    zone: TimeZone,
): String {
    val minutes = (now - time).inWholeMinutes.coerceAtLeast(0).toInt()
    return when {
        minutes < 1 -> "Just now"
        minutes < MINUTES_PER_HOUR -> "$minutes min ago"
        minutes < HOURS_PER_DAY * MINUTES_PER_HOUR -> "${minutes / MINUTES_PER_HOUR} h ago"
        else -> daysAgoText(time, now, zone)
    }
}

/** A day or more ago: the days are counted on the calendar of [zone], so late evening is still "Yesterday". */
private fun daysAgoText(
    time: Instant,
    now: Instant,
    zone: TimeZone,
): String {
    val then = time.toLocalDateTime(zone).date
    val days = then.daysUntil(now.toLocalDateTime(zone).date)
    return when {
        days <= 1 -> "Yesterday"
        days < DAYS_PER_WEEK -> "$days days ago"
        days < TWO_WEEKS -> "Last week"
        days < TWO_MONTHS -> "${days / DAYS_PER_WEEK} weeks ago"
        else -> "${then.day} ${monthNames[then.month.number - 1]} ${then.year}"
    }
}

/** The time of a suggestion as the page says it; a time that is not a time is shown as the computer sent it. */
internal fun whenText(
    time: String,
    now: Instant,
    zone: TimeZone,
): String = runCatching { Instant.parse(time) }.getOrNull()?.let { agoText(it, now, zone) } ?: time

/**
 * Where a suggestion came from, as a line: a record it was seen in, or the Time tracker's numbers. The card already
 * says in its head that one is from the Time tracker, so on the card it only says when.
 */
internal fun whereText(
    suggestion: Suggestion,
    now: Instant,
    zone: TimeZone,
    onCard: Boolean,
): String {
    val time = whenText(suggestion.time, now, zone)
    return when {
        suggestion.source != TIME_TRACKER_SOURCE -> "Seen in ${connectorName(suggestion.source)}, $time"
        onCard -> "Made $time"
        else -> "From your Time tracker, $time"
    }
}

/** Who the suggestion is from, for the head of its card. */
internal fun bylineText(suggestion: Suggestion): String =
    when {
        suggestion.source == TIME_TRACKER_SOURCE -> "From your Time tracker"
        suggestion.ask == SuggestionAsk.IDEA -> "Your idea"
        else -> "From ${suggestion.from}"
    }

/**
 * The note of a done Log my time that did not log all of it. A run that is not done, or a suggestion that logs no
 * time, has none.
 */
internal fun loggedNote(suggestion: Suggestion): RowNote {
    val done = suggestion.group == SuggestionGroup.DONE && suggestion.run?.status == RunStatus.DONE
    return when {
        !done -> RowNote.NONE

        suggestion.logged == LOGGED_PARTLY -> RowNote.PARTLY_SUBMITTED

        suggestion.logged == LOGGED_NOTHING -> RowNote.NOTHING_SUBMITTED

        suggestion.logged == LOGGED_UNKNOWN -> RowNote.NOT_CONFIRMED

        // `all` and a logged word the phone does not know say nothing.
        suggestion.logged == LOGGED_ALL || suggestion.logged == null -> RowNote.NONE

        else -> RowNote.NOT_CONFIRMED
    }
}

/** The words of a [RowNote], as the computer's rows and cards have them; empty for no note. */
fun noteText(note: RowNote): String =
    when (note) {
        RowNote.NONE -> ""
        RowNote.WORKING -> "Working on it"
        RowNote.PARTLY_SUBMITTED -> "Partly submitted"
        RowNote.NOTHING_SUBMITTED -> "Nothing submitted"
        RowNote.NOT_CONFIRMED -> "Not confirmed"
    }

/** The minutes of a planned line in words: "40 min", "1 h 35 min", "2 h". */
internal fun plannedMinutes(minutes: Int): String {
    val hours = minutes / MINUTES_PER_HOUR
    val rest = minutes % MINUTES_PER_HOUR
    return when {
        hours == 0 -> "$rest min"
        rest == 0 -> "$hours h"
        else -> "$hours h $rest min"
    }
}

/** One line Log my time would add: "ROL-1, 2026-12-01: 40 min". */
internal fun plannedLine(line: SuggestionPending): String =
    "${line.ticket}, ${line.day}: ${plannedMinutes(line.minutes)}"
