package cf.construct.mobile.feature.memory

/** How many tasks and links of each kind a card shows. */
internal const val PEEK_SIZE = 3

/**
 * The kinds a counted thing is linked to through the tasks, as the computer's page links them: an activity serves
 * a project, a project is about a product; an activity and a product have no link.
 */
private val linkedKinds: Map<String, List<String>> =
    mapOf(
        PROJECT to listOf(ACTIVITY, PRODUCT),
        ACTIVITY to listOf(PROJECT),
        PRODUCT to listOf(PROJECT),
    )

/** What the Time tracker counted for one thing: its time, its tasks (the longest first) and the things it links to. */
internal class TrackedPart(
    val weeks: TrackedWeeks,
    val tasks: List<TrackedTask>,
    val linked: List<TrackedLinks>,
)

/** A page lists this many rows of a list of what the Time tracker counted; the rest open with "Show full history". */
const val TRACKED_SHOWN = 4

/**
 * The part of the thing of [kind] named [name]. [idOf] gives the id of the counted thing of a kind and a name, or
 * null when there is none: work no activity holds is named "Not classified" and has no page.
 */
internal fun partOf(
    tracked: Tracked,
    kind: String,
    name: String,
    idOf: (kind: String, name: String) -> String?,
): TrackedPart {
    val tasks =
        tracked.tasks
            .filter { it.nameIn(kind) == name }
            .sortedWith(compareByDescending<TrackedTask> { it.minutes }.thenBy { it.name.lowercase() })
    val linked =
        linkedKinds.getValue(kind).mapNotNull { other ->
            val times = linkedMinutes(tasks, other)
            val links =
                times
                    .filter { (_, minutes) -> minutes > 0 }
                    .map { (linkName, minutes) -> TrackedLink(idOf(other, linkName), linkName, minutes) }
                    .sortedWith(compareByDescending<TrackedLink> { it.minutes }.thenBy { it.name.lowercase() })
            if (links.isEmpty()) null else TrackedLinks(other, links)
        }
    return TrackedPart(tracked.weeksOf(kind, name), tasks, linked)
}

private fun linkedMinutes(
    tasks: List<TrackedTask>,
    other: String,
): Map<String, Int> =
    tasks
        .map { task ->
            (
                if (other ==
                    ACTIVITY
                ) {
                    task.activity.ifEmpty { NOT_CLASSIFIED }
                } else {
                    task.nameIn(other)
                }
            ) to task
        }.filter { it.first.isNotEmpty() }
        .groupBy({ it.first }, { it.second.minutes })
        .mapValues { it.value.sum() }

/** What a card shows of the part: the first of its tasks, each name once, and of each kind of link. */
internal fun TrackedPart.peek(): TrackedPeek {
    val names = tasks.map { it.name }.distinct()
    return TrackedPeek(
        tasks = names.take(PEEK_SIZE),
        moreTasks = (names.size - PEEK_SIZE).coerceAtLeast(0),
        linked =
            linked.map {
                TrackedLinks(it.kind, it.links.take(PEEK_SIZE), (it.links.size - PEEK_SIZE).coerceAtLeast(0))
            },
    )
}
