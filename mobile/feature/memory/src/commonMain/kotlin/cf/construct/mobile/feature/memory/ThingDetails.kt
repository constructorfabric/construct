package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact
import kotlinx.datetime.LocalDate
import kotlinx.datetime.TimeZone
import kotlinx.datetime.toLocalDateTime
import kotlin.time.Instant

/** Someone an entry names. [id] opens their page, and is null when the profile has no one thing of that name. */
data class PageName(
    val text: String,
    val id: String? = null,
    /** Whether it is the person whose profile this is: the app words it "You". */
    val you: Boolean = false,
)

/** Where an entry was read: "Zulip: DM with Maria". [tool] is its tool, "Zulip", or the empty text without one. */
data class PageSource(
    val tool: String,
    val text: String,
)

/** The quiet line under an entry: who it is about, its ticket and where it was read. Each part may be missing. */
data class PageDetails(
    /** Who does it, decided it, asked it, or whom to follow up with. */
    val who: PageName? = null,
    /** Who made a promise, and to whom. */
    val from: PageName? = null,
    val to: PageName? = null,
    val ticket: String = "",
    val source: PageSource? = null,
)

/** The words the profile has for the person it is about. */
private val ownWords = setOf("you", "me")

private const val TOOL_END = ": "

/** A ticket's id, such as "CB-214". */
private val ticketId = Regex("[A-Z][A-Z0-9]*-[0-9]+")

/** Whether [text] is the id of a ticket and nothing else: it is drawn as one. */
fun isTicket(text: String): Boolean = ticketId.matches(text)

/** The things of the profile by name, so that a name in an entry opens its page. */
internal class Names(
    facts: List<MemoryFact>,
) {
    private val ids: Map<String, List<String>> =
        facts.filter { it.isThing() }.groupBy({ it.displayText().lowercase() }, { it.factId })

    /** The name [text] as an entry shows it, or null for the empty text. Two things of one name open neither. */
    fun of(text: String): PageName? =
        when {
            text.isBlank() -> null
            text.trim().lowercase() in ownWords -> PageName(text.trim(), you = true)
            else -> PageName(text.trim(), ids[text.trim().lowercase()]?.singleOrNull())
        }
}

/** What the fields of [fact] tell of its people, its ticket and its source. */
internal fun detailsOf(
    fact: MemoryFact,
    names: Names,
): PageDetails {
    val fields = fact.fields()
    return PageDetails(
        who = names.of(fields.text("who")) ?: names.of(fields.text("with")),
        from = names.of(fields.text("from")),
        to = names.of(fields.text("to")),
        ticket = fields.text("ticket"),
        source = sourceOf(fields.text("source")),
    )
}

private fun sourceOf(text: String): PageSource? =
    if (text.isBlank()) null else PageSource(text.substringBefore(TOOL_END, missingDelimiterValue = ""), text)

/** The item with its details, and the day it was finished when it is done. */
internal fun PageCommitment.detailed(
    fact: MemoryFact,
    names: Names,
    today: LocalDate,
    zone: TimeZone,
): PageCommitment {
    val finished =
        if (done) {
            runCatching { Instant.parse(fact.storedAt).toLocalDateTime(zone).date }.getOrNull()
        } else {
            null
        }
    return copy(details = detailsOf(fact, names), doneOn = finished?.toString(), doneToday = finished == today)
}
