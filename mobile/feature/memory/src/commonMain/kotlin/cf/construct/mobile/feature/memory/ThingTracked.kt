package cf.construct.mobile.feature.memory

/** A task the Time tracker counted, with its time and the other things and the ticket it names. */
data class PageTrackedTask(
    val name: String,
    val minutes: Int,
    /** The names of the other kinds of thing the task names, then its ticket. */
    val details: List<String>,
)

/** What the Time tracker counted for the thing: its time, its tasks and the things it is linked to, each with time. */
data class PageTracked(
    val weeks: TrackedWeeks,
    val tasks: List<PageTrackedTask>,
    val linked: List<TrackedLinks>,
    /** Whether only the Time tracker knows the thing: it has no notes, people or links of its own. */
    val trackerOnly: Boolean,
)

internal fun TrackedPart.page(
    kind: String,
    trackerOnly: Boolean,
): PageTracked =
    PageTracked(
        weeks = weeks,
        tasks =
            tasks.map { task ->
                val others = listOf(PROJECT, ACTIVITY, PRODUCT).filter { it != kind }.map { task.nameIn(it) }
                PageTrackedTask(task.name, task.minutes, (others + task.ticket).filter { it.isNotEmpty() })
            },
        linked = linked,
        trackerOnly = trackerOnly,
    )

/** The ids of the things a page links to through the Time tracker. */
internal fun PageTracked.linkedIds(): Set<String> = linked.flatMap { group -> group.links.mapNotNull { it.id } }.toSet()
