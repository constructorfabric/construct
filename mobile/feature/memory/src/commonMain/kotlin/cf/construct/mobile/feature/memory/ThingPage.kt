package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.MemoryLink
import kotlinx.datetime.TimeZone
import kotlinx.datetime.toLocalDateTime
import kotlinx.serialization.json.JsonObject
import kotlin.time.Instant

/** How many open items of a card of the page show before "Show full history" and how many done ones. */
const val OPEN_SHOWN = 4
const val DONE_SHOWN = 2

/** What an open item is: an action the person does, a promise they made, or something to follow up. */
enum class CommitmentKind { ACTION, PROMISE, FOLLOW_UP }

/** An open or done item of a thing, with how its due day stands. A done item has no tone: it is crossed out. */
data class PageCommitment(
    val id: String,
    val kind: CommitmentKind,
    val text: String,
    /** The due day as `YYYY-MM-DD`, or null. */
    val due: String? = null,
    val tone: DueTone? = null,
    /** Days from today to [due]: negative when it is past. */
    val dueInDays: Int? = null,
    val done: Boolean = false,
    val details: PageDetails = PageDetails(),
    /** The day a done item was finished (`YYYY-MM-DD`): the day the profile stored it as done. Null for an open one. */
    val doneOn: String? = null,
    /** Whether [doneOn] is today. */
    val doneToday: Boolean = false,
)

data class PageDecision(
    val id: String,
    val text: String,
    /** The day it was decided (`YYYY-MM-DD`); the day it was stored when the profile has no date. */
    val date: String,
    val details: PageDetails = PageDetails(),
)

data class PageQuestion(
    val id: String,
    val text: String,
    /** The day it was asked (`YYYY-MM-DD`). */
    val askedAt: String,
    /** The answer, or the empty text while the question is open. */
    val answer: String,
    val details: PageDetails = PageDetails(),
)

data class PageMetric(
    val id: String,
    val label: String,
    val value: String,
    val note: String,
)

/** The round or square mark that leads a thing: the initials of its name and the number that picks its colour. */
data class ThingMark(
    val initials: String,
    val shade: Int,
)

/** The thing whose page is under the open one, so Back can name it; its kind words it. */
data class PageBelow(
    val kind: String,
    val space: MemorySpace,
)

/** A person who works on the thing, with what they do on it. */
data class PageWorking(
    val id: String,
    val name: String,
    val what: String,
    val mark: ThingMark = markOf(name),
    /** The day they started on it (`YYYY-MM-DD`), or null when the profile does not say. */
    val since: String? = null,
    /** The ticket of the work, or the empty text. */
    val ticket: String = "",
)

/** A linked thing that has a page of its own. */
data class PageRelated(
    val id: String,
    val kind: String,
    val space: MemorySpace,
    val name: String,
    /** What the linked thing is, in its own words: its summary, or the empty text when it has none. */
    val line: String,
    val mark: ThingMark = markOf(name),
)

data class PageRow(
    val label: String,
    val value: String,
)

data class PageLearned(
    val tool: String,
    val count: Long,
)

/** What the page of one thing shows. The page is read-only: nothing on it changes the profile. */
data class ThingPage(
    val id: String,
    val kind: String,
    val space: MemorySpace,
    val name: String,
    val status: String,
    val summary: String,
    val overdue: Int,
    val dueSoon: Int,
    /** When the thing, or something it owns, last changed, in words. */
    val changed: Ago?,
    /** The year of today, so a day of another year is written with its year. */
    val todayYear: Int,
    val rows: List<PageRow>,
    val actions: List<PageCommitment>,
    val promises: List<PageCommitment>,
    val followUps: List<PageCommitment>,
    val decisions: List<PageDecision>,
    val questions: List<PageQuestion>,
    val metrics: List<PageMetric>,
    val working: List<PageWorking>,
    val related: List<PageRelated>,
    val learnedFrom: List<PageLearned>,
    /** What the Time tracker counted for the thing in the last two weeks; null when it counted nothing for it. */
    val tracked: PageTracked? = null,
    val mark: ThingMark = markOf(name),
)

internal const val WORKS_ON = "works_on"
private const val MEMBER_OF = "member_of"

// `profession` is shown as the status line of a person, so it is no row.
private val shownFields = setOf("name", "status", "summary", "description", "space", "profession")

/** The things linked to [thing]: the people who work on it, and the other linked things. */
private fun neighbours(
    thing: MemoryFact,
    links: List<MemoryLink>,
    byId: Map<String, MemoryFact>,
): Pair<List<PageWorking>, List<PageRelated>> {
    val working = mutableListOf<PageWorking>()
    val related = LinkedHashMap<String, PageRelated>()
    for (link in links) {
        val outgoing = link.from == thing.factId
        val other = if (outgoing || link.to == thing.factId) byId[if (outgoing) link.to else link.from] else null
        if (other == null || other.factId == thing.factId) continue
        val fields = link.fields as? JsonObject
        if (link.link == WORKS_ON && !outgoing && other.entityKind == "person") {
            val what = fields.text("task").ifEmpty { fields.text("role") }
            val since = day(fields.text("since"))?.toString()
            val ticket = fields.text("ticket")
            working += PageWorking(other.factId, other.displayText(), what, since = since, ticket = ticket)
        } else if (other.isThing()) {
            val space = other.spaceOfThing()
            val name = other.displayText()
            related[other.factId] = PageRelated(other.factId, other.entityKind, space, name, other.summaryText())
        }
    }
    return working.sortedBy { it.name.lowercase() } to related.values.sortedBy { it.name.lowercase() }
}

/** The names of what [thing] points at through links of kind [link], joined. */
private fun named(
    thing: MemoryFact,
    link: String,
    links: List<MemoryLink>,
    byId: Map<String, MemoryFact>,
): String =
    links
        .filter { it.link == link && it.from == thing.factId }
        .mapNotNull { byId[it.to] }
        .map { it.fields().text("name") }
        .filter { it.isNotEmpty() }
        .joinToString(", ")

/** The lines of a thing's own profile: each field that has a text, but the ones the page shows in another place. */
internal fun fieldRows(thing: MemoryFact): List<PageRow> {
    // The field that names the thing shows as its name, not again as a row.
    val shown = shownFields + listOfNotNull(thing.nameKey())
    return thing.fields()?.entries.orEmpty().filter { it.key !in shown }.mapNotNull { (key, value) ->
        val text = value.scalar()
        if (text.isEmpty()) null else PageRow(fieldName(key), text)
    }
}

private fun rowsOf(
    thing: MemoryFact,
    links: List<MemoryLink>,
    byId: Map<String, MemoryFact>,
): List<PageRow> {
    val fields = fieldRows(thing)
    if (thing.entityKind != "person") return fields
    val team = named(thing, MEMBER_OF, links, byId)
    val works = named(thing, WORKS_ON, links, byId)
    return fields +
        listOfNotNull(
            team.takeIf { it.isNotEmpty() }?.let { PageRow("Team", it) },
            works.takeIf { it.isNotEmpty() }?.let { PageRow("Works on", it) },
        )
}

/** Builds the page of [thing] from the profile. */
internal fun thingPage(
    thing: MemoryFact,
    profile: MemoryFacts,
    now: Instant,
    zone: TimeZone,
    tracked: PageTracked? = null,
): ThingPage {
    val facts = profile.facts
    val links = profile.links
    val learned = profile.learned
    val today = now.toLocalDateTime(zone).date
    val owned = facts.filter { it.owner == thing.factId && !it.isThing() }
    val names = Names(facts)
    val urgent =
        urgency(
            owned.filter { it.entityKind == "commitment" }.mapNotNull { fact ->
                commitmentOf(fact, today)?.let { (item, at) -> item.detailed(fact, names, today, zone) to at }
            },
        )
    val stamps = owned.map { it.storedAt } + thing.storedAt
    val times = stamps.mapNotNull { runCatching { Instant.parse(it) }.getOrNull() }
    val changed = times.maxOrNull()
    val byId = facts.associateBy { it.factId }
    val (working, neighbours) = neighbours(thing, links, byId)
    // A thing the Time tracker links this one to is listed there, with its time, not again here.
    val counted = tracked?.linkedIds().orEmpty()
    val related = neighbours.filter { it.id !in counted }
    return ThingPage(
        id = thing.factId,
        kind = thing.entityKind,
        space = thing.spaceOfThing(),
        name = thing.displayText(),
        status = thing.fields().text("status").ifEmpty { thing.fields().text("profession") },
        summary = thing.summaryText(),
        overdue = urgent.count { !it.done && it.tone == DueTone.OVERDUE },
        dueSoon = urgent.count { !it.done && it.tone == DueTone.SOON },
        changed = changed?.let { ago(it, now, zone) },
        todayYear = today.year,
        rows = rowsOf(thing, links, byId),
        actions = urgent.filter { it.kind == CommitmentKind.ACTION },
        promises = urgent.filter { it.kind == CommitmentKind.PROMISE },
        followUps = urgent.filter { it.kind == CommitmentKind.FOLLOW_UP },
        decisions =
            owned
                .filter { it.entityKind == "decision" }
                .mapNotNull { decisionOf(it, names) }
                .sortedByDescending { it.date },
        questions =
            owned
                .filter { it.entityKind == "question" }
                .mapNotNull { questionOf(it, names) }
                .sortedWith(compareBy<PageQuestion> { it.answer.isNotEmpty() }.thenByDescending { it.askedAt }),
        metrics = owned.filter { it.entityKind == "metric" }.mapNotNull(::metricOf),
        working = working,
        related = related,
        learnedFrom = learnedFrom(learned.filter { it.factId == thing.factId }),
        tracked = tracked,
    )
}

/** A key as a plain name: spaces for `_` and `-`, and a capital. */
internal fun fieldName(key: String): String {
    val spaced = key.replace(Regex("[_-]+"), " ").trim()
    return if (spaced.isEmpty()) key else spaced.replaceFirstChar { it.uppercase() }
}
