package cf.construct.mobile.feature.memory

private const val MINUTES_PER_HOUR = 60

/** Time as the Time tracker shows it: "45 min", "4 h", "1 h 5 min". */
internal fun trackerTime(minutes: Int): String =
    when {
        minutes < MINUTES_PER_HOUR -> "$minutes min"
        minutes % MINUTES_PER_HOUR == 0 -> "${minutes / MINUTES_PER_HOUR} h"
        else -> "${minutes / MINUTES_PER_HOUR} h ${minutes % MINUTES_PER_HOUR} min"
    }

/** The time of each week: "this week 2 h, last week 4 h". */
internal fun weeksText(weeks: TrackedWeeks): String =
    "this week ${trackerTime(weeks.thisWeek)}, last week ${trackerTime(weeks.lastWeek)}"

/** The title of the things of one kind a counted thing is linked to. */
internal fun linkedTitle(kind: String): String =
    when (kind) {
        "project" -> "Projects"
        "product" -> "Products"
        else -> "Activities"
    }

/** The first entries of a list, and "+3 more" when there are more. */
internal fun peekText(
    shown: List<String>,
    more: Int,
): String = (shown + listOfNotNull(if (more > 0) "+$more more" else null)).joinToString(", ")

/** A link with its time: "Planning 2 h". */
internal fun linkText(link: TrackedLink): String = "${link.name} ${trackerTime(link.minutes)}"

/** What a task of a page says besides its name: the other things it names, its ticket and its time. */
internal fun taskDetails(task: PageTrackedTask): String = (task.details + trackerTime(task.minutes)).joinToString(" · ")

/** Said on the page of a thing only the Time tracker knows. */
internal const val TRACKER_ONLY_NOTE =
    "Only the Time tracker knows this one: it is not in your memory yet, " +
        "so it has no notes, people or links of its own."
