package cf.construct.mobile.core.model

import kotlinx.serialization.Serializable

/** What a period of the Time tracker covers: one day, or a week from Monday to Sunday. */
enum class TrackerSpan { DAY, WEEK }

/**
 * One task of the computer's Time tracker over a period: what it is called and its time. A task is named,
 * never quoted from a session, so it holds no text of a message.
 */
@Serializable
data class TrackerTask(
    val name: String,
    val product: String,
    val activity: String,
    val ticket: String,
    val project: String,
    val minutes: Int,
    val sessions: Int,
    /** True when the computer's model could not tell which activity the work is: the page marks it for review. */
    val unclear: Boolean = false,
    /** The link of the ticket in its tracker; empty when it has none. */
    val ticketUrl: String = "",
)

/** An activity of the common list the computer counts with, and the group it is in. */
@Serializable
data class TrackerActivity(
    val name: String,
    val group: String,
)

/** The time of an activity over all the tasks of a period, the tasks the phone was not sent among them. */
@Serializable
data class ActivityTotal(
    val activity: String,
    val minutes: Int,
    val sessions: Int,
    val tasks: Int,
)

/**
 * The computer's Time tracker over one day or one week: the total, the minutes of each day (a week has seven)
 * and the tasks. [start] is the date of the day, or of the week's Monday, in the computer's zone, as
 * `2026-12-01`. A period the computer did not send is not on the copy, and says nothing of zero time.
 */
@Serializable
data class TimeTrackerPeriod(
    val span: TrackerSpan,
    val start: String,
    val totalMinutes: Int,
    val sessionCount: Int,
    val days: List<DayMinutes>,
    val tasks: List<TrackerTask>,
    /** The common list of activities, in its order; empty when the computer sent none. */
    val activities: List<TrackerActivity> = emptyList(),
    /** The time of each activity with time; empty when the computer sent none, and the tasks tell it. */
    val byActivity: List<ActivityTotal> = emptyList(),
)
