package cf.construct.mobile.core.sync

import cf.construct.mobile.core.model.TimeTrackerPeriod
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask
import kotlinx.serialization.json.JsonObject

/** A share of the whole tasks of a period whose `tracker` item folded some of them. */
internal data class TaskPart(
    val span: TrackerSpan,
    val start: String,
    val part: Int,
    val parts: Int,
    val tasks: List<JsonObject>,
)

internal fun trackerTaskPart(item: JsonObject): TaskPart? =
    readOrNull {
        item.text("kind").takeIf { it == "tracker-tasks" }.required()
        TaskPart(
            span = enumOf<TrackerSpan>(item.text("period")).required(),
            start = item.text("start").required(),
            part = item.number("part").required(),
            parts = item.number("parts").required(),
            tasks = item.items("tasks"),
        )
    }

/** The period with its whole list of tasks when every part of it came, and as it is otherwise. */
internal fun TimeTrackerPeriod.withWholeTasks(parts: List<TaskPart>): TimeTrackerPeriod {
    val mine = parts.filter { it.span == span && it.start == start }.sortedBy { it.part }
    val count = mine.firstOrNull()?.parts
    val complete = count != null && mine.map { it.part } == (0 until count).toList() && mine.all { it.parts == count }
    if (!complete) return this
    return readOrNull { copy(tasks = tasksOf(mine.flatMap { it.tasks }, totalMinutes)) } ?: this
}

/** The tasks of a period, their minutes whole and adding up to its total; a task of no whole minute is left out. */
internal fun tasksOf(
    raw: List<JsonObject>,
    total: Int?,
): List<TrackerTask> {
    val whole = wholeMinutes(raw.map { it.decimal("minutes") ?: 0.0 }, total)
    return raw.map(::trackerTask).mapIndexed { index, task -> task.copy(minutes = whole[index]) }.filter {
        it.minutes >
            0
    }
}
