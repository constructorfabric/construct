package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.SessionGroup
import cf.construct.mobile.core.model.TimeTrackerPeriod
import cf.construct.mobile.core.model.TrackerTask

/** The kinds of thing the Time tracker counts, by the names of the profile's kinds. */
internal const val PROJECT = "project"
internal const val PRODUCT = "product"
internal const val ACTIVITY = "activity"

/** The prefix of the id of a thing the Time tracker counted that the profile lacks. */
internal const val TRACKED_ONLY = "time-tracker:"

internal const val NOT_CLASSIFIED = "Not classified"
private const val OTHER_TASKS = "Other tasks"
private const val NO_PRODUCT = "No product"
private const val NO_TICKET = "No ticket"

/** A task the Time tracker counted, with its time over last week and this week. */
internal data class TrackedTask(
    val name: String,
    val project: String,
    val activity: String,
    /** Empty when the task has no product. */
    val product: String,
    /** Empty when the task has no ticket. */
    val ticket: String,
    /** Over last week and this week. */
    val minutes: Int,
    /** Of [minutes], those of this week. */
    val thisWeek: Int,
) {
    /** The name this task gives to a thing of [kind]; empty when it gives none. */
    fun nameIn(kind: String): String =
        when (kind) {
            PROJECT -> project
            PRODUCT -> product
            else -> activity
        }
}

/**
 * What the Time tracker counted last week and this week, under its own names, as the computer's Memory page reads
 * it: the tasks, and the time of each activity (which also counts tasks the phone was not sent).
 */
internal data class Tracked(
    val tasks: List<TrackedTask>,
    val activities: Map<String, TrackedWeeks>,
    /** The time of each project from the period's own list, whose folded rows keep their project. */
    val projects: Map<String, TrackedWeeks> = emptyMap(),
) {
    /** The names of one kind, each once. "Not classified" is no activity, so it is not listed. */
    fun names(kind: String): List<String> =
        when (kind) {
            ACTIVITY -> {
                activities.keys.sorted()
            }

            PROJECT -> {
                (projects.keys + tasks.map { it.project }).filter { it.isNotEmpty() }.distinct().sorted()
            }

            else -> {
                tasks
                    .map { it.nameIn(kind) }
                    .filter { it.isNotEmpty() }
                    .distinct()
                    .sorted()
            }
        }

    /** The time counted for a thing, each week on its own. */
    fun weeksOf(
        kind: String,
        name: String,
    ): TrackedWeeks =
        when (kind) {
            ACTIVITY -> activities[name]
            PROJECT -> projects[name]
            else -> null
        } ?: tasks.filter { it.nameIn(kind) == name }.weeks()
}

internal fun List<TrackedTask>.weeks(): TrackedWeeks {
    val minutes = sumOf { it.minutes }
    val thisWeek = sumOf { it.thisWeek }
    return TrackedWeeks(thisWeek, minutes - thisWeek)
}

/**
 * The tasks of both weeks, a task counted in both once, and the time of each activity. A week the computer did not
 * send counts as no time. Folded rows named "Other tasks" are no task of their own, and "Not classified" is no
 * activity.
 */
internal fun trackedOf(
    last: TimeTrackerPeriod?,
    current: TimeTrackerPeriod?,
): Tracked {
    val rows = counted(last).map { it to false } + counted(current).map { it to true }
    val spelling = productSpellings(rows.map { it.first.product })
    val tasks =
        rows
            .map { (task, now) ->
                val product = spelling[task.product.trim().lowercase()].orEmpty()
                TrackedTask(
                    name = task.name,
                    project = task.project,
                    activity = task.activity,
                    product = product,
                    ticket = task.ticket.takeIf { it != NO_TICKET }.orEmpty(),
                    minutes = task.minutes,
                    thisWeek = if (now) task.minutes else 0,
                )
            }.groupBy { listOf(it.name, it.project, it.activity, it.product, it.ticket) }
            .values
            .map { same ->
                same.first().copy(minutes = same.sumOf { it.minutes }, thisWeek = same.sumOf { it.thisWeek })
            }
    val before = activityMinutes(last)
    val now = activityMinutes(current)
    val activities =
        (before.keys + now.keys)
            .filter { it.isNotEmpty() && it != NOT_CLASSIFIED }
            .sorted()
            .associateWith { TrackedWeeks(thisWeek = now[it] ?: 0, lastWeek = before[it] ?: 0) }
    val projectsBefore = projectMinutes(last)
    val projectsNow = projectMinutes(current)
    val projects =
        (projectsBefore.keys + projectsNow.keys)
            .filter { it.isNotEmpty() }
            .associateWith { TrackedWeeks(thisWeek = projectsNow[it] ?: 0, lastWeek = projectsBefore[it] ?: 0) }
    return Tracked(tasks, activities, projects)
}

/** The minutes of each project in the period's own list, its folded rows included. */
private fun projectMinutes(period: TimeTrackerPeriod?): Map<String, Int> =
    period
        ?.tasks
        .orEmpty()
        .groupBy { it.project }
        .mapValues { (_, tasks) -> tasks.sumOf { it.minutes } }

/**
 * The tasks of the period. Its list is whole unless it has rows folded into "Other tasks", which a computer that sends
 * no whole list leaves; then the sessions beside it, which name the tasks that still fit their line, are read.
 */
private fun counted(period: TimeTrackerPeriod?): List<TrackerTask> {
    val tasks = period?.tasks.orEmpty()
    val groups =
        period
            ?.sessions
            ?.groups
            ?.get(TASK_GROUP)
            .orEmpty()
    return when {
        tasks.none { it.name == OTHER_TASKS } -> tasks
        groups.isEmpty() -> tasks.filter { it.name != OTHER_TASKS }
        else -> groups.mapNotNull(::groupTask)
    }
}

/** The task a group of sessions names, or null for a key of fewer parts or a group of no time. */
private fun groupTask(group: SessionGroup): TrackerTask? {
    val parts = group.name.split(KEY_SEPARATOR)
    val minutes = group.spans.sumOf { it.minutes }
    if (parts.size < KEY_PARTS || minutes == 0) return null
    return TrackerTask(parts[0], parts[1], parts[2], parts[TICKET_PART], parts[PROJECT_PART], minutes, group.spans.size)
}

private const val TASK_GROUP = "task"
private const val KEY_SEPARATOR = "\u001f"
private const val KEY_PARTS = 5
private const val TICKET_PART = 3
private const val PROJECT_PART = 4

/**
 * The minutes of each activity of the period: its tasks' minutes, as the computer's page adds them, or the computer's
 * totals when the list folded tasks it did not send whole.
 */
private fun activityMinutes(period: TimeTrackerPeriod?): Map<String, Int> {
    val totals = period?.byActivity.orEmpty()
    val folded = period?.tasks.orEmpty().any { it.name == OTHER_TASKS }
    return if (totals.isEmpty() || !folded) {
        counted(period).groupBy { it.activity }.mapValues { (_, tasks) -> tasks.sumOf { it.minutes } }
    } else {
        totals.groupBy { it.activity }.mapValues { (_, same) -> same.sumOf { it.minutes } }
    }
}

/**
 * The spelling each product takes, by its lower-case name: the one the tasks write most often, the first in order of
 * the letters on a tie. A task with no product, or "No product", has none.
 */
private fun productSpellings(products: List<String>): Map<String, String> =
    products
        .filter { it.isNotBlank() && it != NO_PRODUCT }
        .groupBy { it.trim().lowercase() }
        .mapValues { (_, spellings) ->
            spellings
                .groupingBy { it }
                .eachCount()
                .entries
                .sortedWith(compareByDescending<Map.Entry<String, Int>> { it.value }.thenBy { it.key })
                .first()
                .key
        }
