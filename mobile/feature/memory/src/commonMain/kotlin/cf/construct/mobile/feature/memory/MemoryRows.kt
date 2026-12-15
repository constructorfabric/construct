package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryLearned
import cf.construct.mobile.core.model.MemoryLink
import kotlinx.datetime.TimeZone
import kotlinx.datetime.daysUntil
import kotlinx.datetime.toLocalDateTime
import kotlin.time.Instant

/**
 * The kinds of the old four-category facts. A computer that sends no linked profile gives only these (the copy keeps
 * them as things, see `legacyFact`), so the page lists them, last, rather than turn that person's profile into
 * "nothing is learned yet". A computer with the linked profile sends none.
 */
internal val LEGACY_KINDS: List<String> = listOf("identity", "role", "skill", "preference")

/**
 * The tab of the persons of Personal ("People"). A person of Work, or of no space, is in the `person` tab
 * ("Colleagues"). The colon keeps it apart from any kind the computer registers.
 */
const val PERSONAL_PEOPLE = "person:personal"

/**
 * The tabs of the page, in the order of the design: the kinds of the computer's Work page, then the persons of
 * Personal, then the old four-category facts. The things of one kind are in one tab whatever their space, but persons.
 */
internal val tabKinds: List<String> =
    listOf("project", "product", "activity", "team", "competitor", "person", "customer", "partner", PERSONAL_PEOPLE) +
        LEGACY_KINDS

private val thingKinds: Set<String> = tabKinds.toSet() - PERSONAL_PEOPLE

/** The kinds of the entries a thing owns, and of the sources: they show on a thing's page, not as things. */
private val ENTRY_KINDS: Set<String> = setOf("commitment", "decision", "question", "metric", "source")

/** A day is due soon when it falls today or in the next two days. */
internal const val DUE_SOON = 2

/** How many lines of the profile a card shows when nothing was finished on its thing, and how many people. */
private const val KEY_FACTS = 2
private const val PEOPLE_SHOWN = 4
private const val TOOLS_SHOWN = 3
private const val MINUTES_PER_HOUR = 60
private const val HOURS_PER_DAY = 24
private const val DAYS_PER_WEEK = 7
private const val TWO_WEEKS = 14
private const val TWO_MONTHS = 60

/**
 * Whether the computer's Memory page lists the fact as a thing: a kind it names, or any other kind but the entries and
 * `me` when no thing owns the fact and it has a name.
 */
internal fun MemoryFact.isThing(): Boolean =
    entityKind in thingKinds ||
        (entityKind != "me" && entityKind !in ENTRY_KINDS && owner == null && nameText().isNotEmpty())

internal fun MemoryFact.spaceOfThing(): MemorySpace =
    if (space ==
        "personal"
    ) {
        MemorySpace.PERSONAL
    } else {
        MemorySpace.WORK
    }

/** The tab that lists the thing: its kind, but [PERSONAL_PEOPLE] for a person of Personal. */
internal fun MemoryFact.tabKind(): String =
    if (entityKind == "person" && spaceOfThing() == MemorySpace.PERSONAL) PERSONAL_PEOPLE else entityKind

private fun MemoryFact.text(key: String): String = fields().text(key)

private fun MemoryFact.status(): String = text("status").ifEmpty { text("profession") }

/** The things of the copy that a tab can list, with the things each one owns. */
internal class Book(
    facts: List<MemoryFact>,
    links: List<MemoryLink> = emptyList(),
    private val tracked: Tracked? = null,
    learned: List<MemoryLearned> = emptyList(),
) {
    private val tools: Map<String, List<String>> =
        learned.groupBy { it.factId }.mapValues { (_, items) ->
            learnedFrom(items).sortedByDescending { it.count }.take(TOOLS_SHOWN).map { it.tool }
        }

    /** Every thing of the profile, whether the list shows it or not. */
    private val profileThings: List<MemoryFact> = facts.filter { it.isThing() }
    private val lined: Lined? = tracked?.let { inLineWith(profileThings, it) }
    val things: List<MemoryFact> = lined?.things ?: profileThings
    private val owned: Map<String, List<MemoryFact>> =
        facts.filter { !it.isThing() && it.owner != null }.groupBy { it.owner.orEmpty() }
    private val workers: Map<String, List<MemoryFact>> = workersOf(facts, links)
    private val ids: Map<TrackedRef, String> =
        lined
            ?.counted
            .orEmpty()
            .entries
            .associate { it.value to it.key }

    /** The tabs that have things, with counts: the ones the page names first, then the other kinds by name. */
    fun tabs(): List<MemoryTab> {
        val counts = things.groupingBy { it.tabKind() }.eachCount()
        val kinds =
            tabKinds.filter { it in counts } +
                counts.keys.filter { it !in tabKinds }.sortedWith(String.CASE_INSENSITIVE_ORDER)
        return kinds.map { MemoryTab(it, counts.getValue(it)) }
    }

    /**
     * The cards, one section for each tab in order: those of the tab [kind], or of every tab when it is null, whose
     * name, summary or status holds [search] (any case), by name.
     */
    fun sections(
        kind: String?,
        search: String,
        now: Instant,
        zone: TimeZone,
    ): List<MemorySection> {
        val wanted = search.trim().lowercase()
        val matching =
            things
                .filter { kind == null || it.tabKind() == kind }
                .filter { wanted.isEmpty() || it.searchText().contains(wanted) }
                .groupBy { it.tabKind() }
        return tabs().mapNotNull { tab ->
            matching[tab.kind]?.sortedBy { it.displayText().lowercase() }?.let { found ->
                MemorySection(tab.kind, found.map { row(it, now, zone) })
            }
        }
    }

    /**
     * How many open items are past their due day on the day of [now] in [zone], on every thing of the profile: one the
     * Time tracker leaves out of the list is the one most likely to be late.
     */
    fun overdue(
        now: Instant,
        zone: TimeZone,
    ): Int {
        val today = now.toLocalDateTime(zone).date
        return profileThings.sumOf { thing ->
            owned[thing.factId].orEmpty().count { fact ->
                val item = if (fact.entityKind == "commitment") commitmentOf(fact, today)?.first else null
                item != null && !item.done && item.tone == DueTone.OVERDUE
            }
        }
    }

    private fun MemoryFact.searchText(): String =
        listOf(displayText(), summaryText(), status()).joinToString("\n").lowercase()

    /** What the Time tracker counted for [thing]; null for a thing it did not count. */
    fun part(thing: MemoryFact): TrackedPart? {
        val ref = lined?.counted?.get(thing.factId)
        return if (tracked == null ||
            ref == null
        ) {
            null
        } else {
            partOf(tracked, ref.kind, ref.name) { kind, name -> ids[TrackedRef(kind, name)] }
        }
    }

    fun row(
        thing: MemoryFact,
        now: Instant,
        zone: TimeZone,
    ): MemoryRow {
        val things = owned[thing.factId].orEmpty()
        val changed = (things.map { it.storedAt } + thing.storedAt).mapNotNull { parse(it) }.maxOrNull()
        val part = part(thing)
        val trackerOnly = thing.factId.startsWith(TRACKED_ONLY)
        val lastWorked = lastWorked(things)
        val people = workers[thing.factId].orEmpty()
        return MemoryRow(
            id = thing.factId,
            kind = thing.entityKind,
            name = thing.displayText(),
            // A person has no status: what they do is the line under their name.
            status = thing.status(),
            changedAt = (changed?.toString() ?: thing.storedAt),
            changed = changed?.let { ago(it, now, zone) },
            lastWorked = lastWorked,
            keyFacts = if (lastWorked == null) fieldRows(thing).take(KEY_FACTS) else emptyList(),
            people = people.take(PEOPLE_SHOWN).map(::personOf),
            morePeople = (people.size - PEOPLE_SHOWN).coerceAtLeast(0),
            weeks = part?.weeks,
            peek = part?.takeIf { trackerOnly }?.peek(),
            trackerOnly = trackerOnly,
            tools = tools[thing.factId].orEmpty(),
        )
    }

    /** The text of the newest done action among [entries]: the last step finished on the thing. */
    private fun lastWorked(entries: List<MemoryFact>): String? =
        entries
            .filter { it.entityKind == "commitment" && it.isDone() && it.isAction() }
            .sortedByDescending { it.storedAt }
            .firstNotNullOfOrNull { fact -> fact.text("text").ifEmpty { fact.text("title") }.ifEmpty { null } }
}

private fun MemoryFact.isAction(): Boolean = commitmentKind(text("kind")) == CommitmentKind.ACTION

private fun parse(time: String): Instant? = runCatching { Instant.parse(time) }.getOrNull()

/** How long ago [time] was, in the steps of the computer's page. */
internal fun ago(
    time: Instant,
    now: Instant,
    zone: TimeZone,
): Ago {
    val minutes = (now - time).inWholeMinutes.coerceAtLeast(0).toInt()
    return when {
        minutes < 1 -> {
            Ago(AgoUnit.NOW)
        }

        minutes < MINUTES_PER_HOUR -> {
            Ago(AgoUnit.MINUTES, minutes)
        }

        minutes < HOURS_PER_DAY * MINUTES_PER_HOUR -> {
            Ago(AgoUnit.HOURS, minutes / MINUTES_PER_HOUR)
        }

        else -> {
            val days = time.toLocalDateTime(zone).date.daysUntil(now.toLocalDateTime(zone).date)
            when {
                days <= 1 -> Ago(AgoUnit.YESTERDAY)
                days < DAYS_PER_WEEK -> Ago(AgoUnit.DAYS, days)
                days < TWO_WEEKS -> Ago(AgoUnit.LAST_WEEK)
                days < TWO_MONTHS -> Ago(AgoUnit.WEEKS, days / DAYS_PER_WEEK)
                else -> Ago(AgoUnit.DATE, date = time.toLocalDateTime(zone).date.toString())
            }
        }
    }
}
