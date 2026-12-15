package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** The kinds whose things are the ones the Time tracker counts, under its names. */
private val countedKinds = listOf(PROJECT, PRODUCT, ACTIVITY)

/** A thing of the Time tracker: its kind and the name it counts it under. */
internal data class TrackedRef(
    val kind: String,
    val name: String,
)

/** The things of a book made in line with the Time tracker, and for each one it counted the name it counts it under. */
internal class Lined(
    val things: List<MemoryFact>,
    val counted: Map<String, TrackedRef>,
)

/**
 * The things made to tell the Time tracker's story, as the computer's page does: the work projects, products and
 * activities the last two weeks did not count leave, those they counted that the profile lacks come in as things
 * with no profile entry, and each one that stays takes the name the Time tracker gives it. A profile entry is matched
 * by its name in any case: a work one first, then a personal one, which stays whether the Time tracker counted it or
 * not, so a name is never listed twice.
 */
internal fun inLineWith(
    things: List<MemoryFact>,
    tracked: Tracked,
): Lined {
    val isCounted = { thing: MemoryFact ->
        thing.entityKind in countedKinds && thing.spaceOfThing() == MemorySpace.WORK
    }
    val rest = things.filterNot(isCounted).toMutableList()
    val counted = mutableMapOf<String, TrackedRef>()
    for (kind in countedKinds) {
        val names = tracked.names(kind)
        val work = matched(names, things.filter { isCounted(it) && it.entityKind == kind })
        val personal =
            matched(
                names.filter { it !in work },
                things.filter { it.entityKind == kind && it.spaceOfThing() == MemorySpace.PERSONAL },
            )
        for (name in names) {
            val entry = work[name] ?: personal[name]
            if (entry != null && entry in personal.values) rest.remove(entry)
            val thing = entry?.renamed(name) ?: untracked(kind, name)
            rest += thing
            counted[thing.factId] = TrackedRef(kind, name)
        }
    }
    return Lined(rest, counted)
}

/** A thing the Time tracker counted that the profile lacks. */
private fun untracked(
    kind: String,
    name: String,
) = MemoryFact("$TRACKED_ONLY$kind:$name", kind, kind, buildJsonObject { put("name", name) }, "", space = "work")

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
