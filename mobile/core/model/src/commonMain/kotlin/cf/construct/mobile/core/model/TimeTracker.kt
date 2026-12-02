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
)
