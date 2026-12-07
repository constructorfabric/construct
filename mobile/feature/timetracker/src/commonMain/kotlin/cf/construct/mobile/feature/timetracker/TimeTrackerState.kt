package cf.construct.mobile.feature.timetracker

import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask

/** The ways the time spent is added up, as the computer's Time tracker has them. */
enum class SpentBy { PROJECT, ACTIVITY, TICKET }

/** How far back the period the page stands on is: the one of today, the one right before it, or an earlier one. */
enum class PeriodAge { CURRENT, PREVIOUS, EARLIER }

/** A date as the computer's calendar names it: no time zone, so that Swift and Kotlin read it the same. */
data class TrackerDay(
    val year: Int,
    val month: Int,
    val day: Int,
)

/** One row of the time spent: a project, an activity type or a ticket, with its share and the tasks behind it. */
data class SpentRow(
    val name: String,
    val minutes: Int,
    /** How many tasks the row adds up. */
    val tasks: Int,
    /** The share of the period's time, in whole percent. */
    val percent: Int,
    /** The project of the row's tasks when they all have one, which a ticket row names under it; else empty. */
    val project: String,
    /** For a ticket row, the link of the ticket in its tracker that a task of it has; else empty. */
    val ticketUrl: String = "",
)

/** An activity of the common list with time in the period: its time, its occurrences and the work behind it. */
data class ActivityRow(
    val name: String,
    val minutes: Int,
    /** How many sessions the activity was found in. */
    val occurrences: Int,
    /** The names of the tasks behind it, each once. */
    val work: List<String>,
    /** Whether one of its tasks is unclear: the page marks it for review. */
    val review: Boolean,
)

/** One session of an opened row: when it first and last counted in the row, its share of the row, and what it is. */
data class SessionLine(
    val start: String,
    val end: String,
    val minutes: Int,
    val tool: String,
    val project: String,
    val ticket: String,
    /** The first characters of the id of the session. */
    val session: String,
    /** The link of [ticket] in its tracker; empty when it has none. */
    val ticketUrl: String = "",
)

/**
 * The sessions behind a row of the time spent or a task, as the computer's page lists them when one is opened: the
 * earliest first. [sent] is false when the computer sent none for it (a copy from before, or a row it left out).
 */
data class OpenSessions(
    val title: String,
    val lines: List<SessionLine>,
    val sent: Boolean,
    /** The link of the ticket the row or task is of, in its tracker; empty when it has none. */
    val ticketUrl: String = "",
)

/** A group of the common list with only its activities that have time in the period. */
data class ActivityGroup(
    val name: String,
    val rows: List<ActivityRow>,
)

/** Everything the Time tracker page shows, in one immutable value. */
data class TimeTrackerState(
    val loading: Boolean = true,
    /** Why the last read failed, or null. */
    val failure: String? = null,
    /** Whether the copy holds anything from a computer. Before the first copy, and after an erase, it does not. */
    val hasCopy: Boolean = false,
    val span: TrackerSpan = TrackerSpan.DAY,
    val by: SpentBy = SpentBy.PROJECT,
    /** The day the page stands on, in the computer's time zone: today until the person moves. */
    val day: TrackerDay? = null,
    /** The first and the last day of the period: the same day, or Monday and Sunday. */
    val first: TrackerDay? = null,
    val last: TrackerDay? = null,
    val today: TrackerDay? = null,
    /** The computer's time zone, such as `Europe/Berlin`. */
    val zoneName: String? = null,
    /** Whether the page stands on today, or on the week of today when it counts weeks. */
    val onToday: Boolean = true,
    /** How far back the period is: today or this week, yesterday or last week, or earlier. */
    val age: PeriodAge = PeriodAge.CURRENT,
    /** Whether a day or a week after the one shown can hold time: nothing is counted for the future. */
    val canGoNext: Boolean = false,
    /** When the copy was last brought up to date (RFC 3339), or null if it never was. */
    val updatedAt: String? = null,
    /** Whether the computer sent this period. When it did not, the page says so and shows no numbers. */
    val sent: Boolean = false,
    val totalMinutes: Int = 0,
    val sessionCount: Int = 0,
    /** The time spent by [by]: the longest first, and no ticket last. */
    val spent: List<SpentRow> = emptyList(),
    /** The tasks of the period, the longest first. */
    val tasks: List<TrackerTask> = emptyList(),
    /** The sessions of the row or task the person opened, or null when none is open. */
    val sessions: OpenSessions? = null,
    /** The groups of the common list with the activities that have time, in the list's order. */
    val activities: List<ActivityGroup> = emptyList(),
) {
    /** Nothing in the copy: the page tells the person to connect a computer. */
    val isEmpty: Boolean get() = !loading && failure == null && !hasCopy

    /** The copy is there but the computer sent nothing for this period: not zero time. */
    val notSent: Boolean get() = hasCopy && !loading && failure == null && !sent
}
