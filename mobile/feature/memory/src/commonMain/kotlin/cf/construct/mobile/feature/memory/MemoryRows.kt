package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact
import kotlinx.datetime.LocalDate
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

/** The tabs of each space, in the order of the computer's Memory page, by the kind each one lists. */
internal val tabKinds: Map<MemorySpace, List<String>> =
    mapOf(
        MemorySpace.WORK to
            listOf("project", "product", "activity", "team", "competitor", "person", "customer", "partner") +
            LEGACY_KINDS,
        MemorySpace.PERSONAL to listOf("person", "project", "activity"),
    )

private val thingKinds: Set<String> = tabKinds.getValue(MemorySpace.WORK).toSet()

/** The kinds of the entries a thing owns, and of the sources: they show on a thing's page, not as things. */
private val ENTRY_KINDS: Set<String> = setOf("commitment", "decision", "question", "metric", "source")

/** A day is due soon when it falls today or in the next two days. */
internal const val DUE_SOON = 2
private const val MINUTES_PER_HOUR = 60
private const val HOURS_PER_DAY = 24
private const val DAYS_PER_WEEK = 7
private const val TWO_WEEKS = 14

/** A row's next is fresh when due at most this many days ago, or with no day and saved at most this long ago. */
private const val FRESH_DAYS = 14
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

private fun MemoryFact.text(key: String): String = fields().text(key)

/** The things of the copy that a tab can list, with the things each one owns. */
internal class Book(
    facts: List<MemoryFact>,
    private val tracked: Tracked? = null,
) {
    private val lined: Lined? = tracked?.let { inLineWith(facts.filter { it.isThing() }, it) }
    val things: List<MemoryFact> = lined?.things ?: facts.filter { it.isThing() }
    private val owned: Map<String, List<MemoryFact>> =
        facts.filter { !it.isThing() && it.owner != null }.groupBy { it.owner.orEmpty() }
    private val ids: Map<TrackedRef, String> =
        lined
            ?.counted
            .orEmpty()
            .entries
            .associate { it.value to it.key }

    /** The kinds the space has things of, with counts: the kinds the page names first, then the others by name. */
    fun tabs(space: MemorySpace): List<MemoryTab> {
        val counts = things.filter { it.spaceOfThing() == space }.groupingBy { it.entityKind }.eachCount()
        val named = tabKinds.getValue(space)
        val kinds =
            named.filter { it in counts } +
                counts.keys.filter { it !in named }.sortedWith(String.CASE_INSENSITIVE_ORDER)
        return kinds.map { MemoryTab(it, counts.getValue(it)) }
    }

    /** The things of one tab whose name holds [search] (any case), by name. */
    fun things(
        space: MemorySpace,
        kind: String,
        search: String,
    ): List<MemoryFact> {
        val wanted = search.trim().lowercase()
        return things
            .filter { it.entityKind == kind && it.spaceOfThing() == space }
            .filter { wanted.isEmpty() || it.displayText().lowercase().contains(wanted) }
            .sortedBy { it.displayText().lowercase() }
    }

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
        val today = now.toLocalDateTime(zone).date
        val part = part(thing)
        val trackerOnly = thing.factId.startsWith(TRACKED_ONLY)
        return MemoryRow(
            id = thing.factId,
            kind = thing.entityKind,
            name = thing.displayText(),
            summary = thing.summaryText(),
            // A person has no status: what they do is the line under their name.
            status = thing.text("status").ifEmpty { thing.text("profession") },
            next = next(things, today, zone),
            changedAt = (changed?.toString() ?: thing.storedAt),
            changed = changed?.let { ago(it, now, zone) },
            weeks = part?.weeks,
            peek = part?.takeIf { trackerOnly }?.peek(),
            trackerOnly = trackerOnly,
        )
    }

    /** The open item the row shows: the earliest due day first, the newest of those with none, and only a fresh one. */
    private fun next(
        entries: List<MemoryFact>,
        today: LocalDate,
        zone: TimeZone,
    ): MemoryNext? {
        val open =
            entries
                .filter { it.entityKind == "commitment" && !it.isDone() }
                .mapNotNull { fact ->
                    val text = fact.text("text").ifEmpty { fact.text("title") }
                    val due = day(fact.text("due"))
                    val stored = parse(fact.storedAt)
                    val fresh =
                        if (due != null) {
                            due.daysUntil(today) <= FRESH_DAYS
                        } else {
                            stored != null && stored.toLocalDateTime(zone).date.daysUntil(today) <= FRESH_DAYS
                        }
                    if (text.isEmpty() || !fresh) null else OpenItem(text, due, stored)
                }
        val first =
            open.minWithOrNull(compareBy<OpenItem, LocalDate?>(nullsLast()) { it.due }.thenByDescending { it.stored })
                ?: return null
        val days = first.due?.let { today.daysUntil(it) }
        return MemoryNext(first.text, first.due?.toString(), toneOf(days, done = false), days)
    }
}

private class OpenItem(
    val text: String,
    val due: LocalDate?,
    val stored: Instant?,
)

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
