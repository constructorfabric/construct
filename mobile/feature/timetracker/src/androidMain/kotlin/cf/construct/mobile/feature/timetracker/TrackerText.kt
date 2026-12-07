package cf.construct.mobile.feature.timetracker

import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

/** The words of the Time tracker page. The phone counts nothing: it words what the copy holds. */
internal object TrackerText {
    const val TITLE = "Time tracker"
    const val SPENT = "Time spent"
    const val TASKS = "Tasks"
    const val NO_TASKS = "No tasks in this period."
    const val DONE = "Done"
    const val NO_TICKET = "No ticket"
    const val OPEN_TICKET = "Open ticket"
    const val NO_SESSIONS = "No sessions."
    const val SESSIONS_NOT_SENT = "The computer has not sent these sessions yet. Sync again on Wi-Fi with it."

    const val ACTIVITIES = "Activities"
    const val NEEDS_REVIEW = "Needs review"
    const val EMPTY_TITLE = "Nothing from your computer yet"
    const val EMPTY_TEXT = "Pair this phone with your computer on the Settings page, and its Time tracker shows here."
    private const val MINUTES_PER_HOUR = 60

    /** Whole minutes as the computer's page shows time: `45 min`, `4 h`, `1 h 5 min`. */
    fun minutes(value: Int): String =
        when {
            value < MINUTES_PER_HOUR -> "$value min"
            value % MINUTES_PER_HOUR == 0 -> "${value / MINUTES_PER_HOUR} h"
            else -> "${value / MINUTES_PER_HOUR} h ${value % MINUTES_PER_HOUR} min"
        }

    fun tasks(count: Int) = if (count == 1) "1 task" else "$count tasks"

    fun occurrences(count: Int) = if (count == 1) "1 occurrence" else "$count occurrences"

    fun taskDetail(task: TrackerTask) = "${task.project} · ${task.activity} · ${task.ticket.ifEmpty { NO_TICKET }}"

    fun openTicket(ticket: String) = "Open $ticket"

    fun notSent(span: TrackerSpan) =
        if (span == TrackerSpan.WEEK) {
            "Your computer has not sent the Time tracker for this week."
        } else {
            "Your computer has not sent the Time tracker for this day."
        }

    /** "Updated Nov 26, 2026, 10:30 AM", or the words for a copy that has no time. */
    fun updated(saved: String?): String {
        val moment = saved?.let { runCatching { Instant.parse(it) }.getOrNull() }
        return if (moment == null) {
            "Not updated from your computer yet."
        } else {
            "Updated " +
                DateTimeFormatter
                    .ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT)
                    .withLocale(Locale.getDefault())
                    .withZone(ZoneId.systemDefault())
                    .format(moment)
        }
    }
}

/** The words that name the period the page stands on. */
internal object TrackerPeriodText {
    /**
     * The period beside the step arrows: "Today · Mon, Dec 7", "Last week · Nov 30 – Dec 6". An earlier one is only
     * its dates.
     */
    fun period(
        range: String,
        age: PeriodAge,
        span: TrackerSpan,
    ): String {
        val name =
            when (age) {
                PeriodAge.CURRENT -> if (span == TrackerSpan.WEEK) "This week" else "Today"
                PeriodAge.PREVIOUS -> if (span == TrackerSpan.WEEK) "Last week" else "Yesterday"
                PeriodAge.EARLIER -> null
            }
        return if (name == null) range else "$name · $range"
    }

    /** The period as a phrase: "today", "last week", "that day". */
    fun periodName(
        age: PeriodAge,
        span: TrackerSpan,
    ): String {
        val week = span == TrackerSpan.WEEK
        return when (age) {
            PeriodAge.CURRENT -> if (week) "this week" else "today"
            PeriodAge.PREVIOUS -> if (week) "last week" else "yesterday"
            PeriodAge.EARLIER -> if (week) "that week" else "that day"
        }
    }

    fun inTotal(name: String) = "in total $name"

    fun noTime(name: String) = "No time tracked $name"

    /** The link back from an earlier period. */
    fun backToCurrent(span: TrackerSpan) = if (span == TrackerSpan.WEEK) "Back to this week" else "Back to today"
}

/** The days of the computer's calendar as the phone words them: its own language and order. */
internal class TrackerDates(
    private val locale: Locale = Locale.getDefault(),
) {
    private val short = DateTimeFormatter.ofPattern("MMM d", locale)
    private val withWeekday = DateTimeFormatter.ofPattern("EEE, MMM d", locale)

    private fun date(day: TrackerDay): LocalDate? =
        runCatching { LocalDate.of(day.year, day.month, day.day) }.getOrNull()

    /** `Wed, Nov 18` for one day, `Nov 16 – Nov 22` for a week. */
    fun range(
        first: TrackerDay,
        last: TrackerDay,
    ): String {
        val from = date(first)
        val to = date(last)
        return when {
            from == null || to == null -> ""
            from == to -> withWeekday.format(from)
            else -> "${short.format(from)} – ${short.format(to)}"
        }
    }
}
