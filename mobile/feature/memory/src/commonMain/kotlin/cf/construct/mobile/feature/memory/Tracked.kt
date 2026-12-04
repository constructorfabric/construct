package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.TimeTrackerPeriod
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * The projects and the activities the Time tracker counted in the current week, under its own names, as the
 * computer's Memory page reads them. "Not classified" is no activity, so Memory does not list it.
 */
internal data class Tracked(
    val projects: List<String>,
    val activities: List<String>,
)

private const val NOT_CLASSIFIED = "Not classified"

/** The kinds whose things are the ones the Time tracker counts, under its names. */
private val countedKinds = listOf("project", "activity")

/** The prefix of the id of a thing the Time tracker counted that the profile lacks: it has no page. */
internal const val TRACKED_ONLY = "time-tracker:"

/** The names of the period's tasks, each once; the folded rows are no project or activity of their own. */
internal fun trackedOf(period: TimeTrackerPeriod): Tracked {
    val tasks = period.tasks.filter { it.name != OTHER_TASKS }

    fun names(of: List<String>) = of.filter { it.isNotEmpty() }.distinct().sorted()
    val activities = period.byActivity.map { it.activity }.ifEmpty { tasks.map { it.activity } }
    return Tracked(
        projects = names(period.tasks.map { it.project }),
        activities = names(activities).filter { it != NOT_CLASSIFIED && it != OTHER },
    )
}

private const val OTHER_TASKS = "Other tasks"
private const val OTHER = "Other"

/**
 * The things made to tell the Time tracker's story, as the computer's page does: the work projects and activities
 * the week did not count leave, those it counted that the profile lacks come in as things with no page, and each
 * one that stays takes the name the Time tracker gives it.
 */
internal fun inLineWith(
    things: List<MemoryFact>,
    tracked: Tracked,
): List<MemoryFact> {
    val counted = { thing: MemoryFact -> thing.entityKind in countedKinds && thing.spaceOfThing() == MemorySpace.WORK }
    val rest = things.filterNot(counted).toMutableList()
    for (kind in countedKinds) {
        val names = if (kind == "project") tracked.projects else tracked.activities
        val taken = matched(names, things.filter { counted(it) && it.entityKind == kind })
        for (name in names) {
            rest += taken[name]?.renamed(name) ?: MemoryFact(
                "$TRACKED_ONLY$kind:$name",
                kind,
                kind,
                buildJsonObject { put("name", name) },
                "",
                space = "work",
            )
        }
    }
    return rest
}

/** The entry of [profile] each name takes: the one with it exactly, then one with it in any case; each serves one. */
private fun matched(
    names: List<String>,
    profile: List<MemoryFact>,
): Map<String, MemoryFact> {
    val taken = mutableMapOf<String, MemoryFact>()
    val rules =
        listOf<(MemoryFact, String) -> Boolean>(
            { thing, name -> thing.displayText() == name },
            { thing, name -> thing.displayText().trim().lowercase() == name.trim().lowercase() },
        )
    for (matches in rules) {
        for (name in names.filter { it !in taken }) {
            profile.firstOrNull { it !in taken.values && matches(it, name) }?.let { taken[name] = it }
        }
    }
    return taken
}

private fun MemoryFact.renamed(name: String): MemoryFact {
    val fields = fields() ?: return this
    return copy(
        value =
            buildJsonObject {
                fields.forEach { (key, value) -> put(key, value) }
                put("name", name)
            },
    )
}
