package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.MemoryLink
import kotlinx.datetime.TimeZone
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Instant

/** The quiet line under each entry of a thing's page: its people, its ticket, its source and the day it was done. */
class ThingDetailsTest {
    private val now = Instant.parse("2026-01-10T08:00:00Z")

    private fun fact(
        id: String,
        kind: String,
        owner: String? = "p1",
        storedAt: String = "2026-01-10T07:00:00Z",
        vararg fields: Pair<String, String>,
    ) = MemoryFact(id, kind, kind, objectOf(*fields), storedAt, space = "work", owner = owner)

    private fun objectOf(vararg fields: Pair<String, String>) =
        JsonObject(fields.associate { (key, value) -> key to JsonPrimitive(value) })

    private val project = fact("p1", "project", owner = null, fields = arrayOf("name" to "Atlas"))
    private val maria = fact("c1", "person", owner = null, fields = arrayOf("name" to "Maria Lopez"))

    private fun page(
        vararg owned: MemoryFact,
        links: List<MemoryLink> = emptyList(),
        zone: TimeZone = TimeZone.UTC,
    ) = thingPage(project, MemoryFacts(listOf(project, maria) + owned, 1, links), now, zone)

    @Test
    fun aPromiseNamesWhoMadeItAndToWhomAndAKnownNameOpensItsPage() {
        val promise =
            fact(
                "m1",
                "commitment",
                fields =
                    arrayOf(
                        "text" to "Send the proposal",
                        "kind" to "promise",
                        "from" to "You",
                        "to" to "Maria Lopez",
                        "source" to "Zulip: DM with Maria",
                    ),
            )

        val details = page(promise).promises.single().details

        assertEquals(PageName("You", you = true), details.from)
        assertEquals(PageName("Maria Lopez", "c1"), details.to)
        assertEquals(PageSource("Zulip", "Zulip: DM with Maria"), details.source)
    }

    @Test
    fun aNameTheProfileDoesNotHaveOrHasTwiceOpensNothing() {
        val other = fact("c2", "person", owner = null, fields = arrayOf("name" to "Maria Lopez"))
        val known = fact("d1", "decision", fields = arrayOf("text" to "Ship it", "who" to "Maria Lopez"))
        val unknown = fact("d2", "decision", fields = arrayOf("text" to "Wait", "who" to "Design review"))

        val names = page(other, known, unknown).decisions.associate { it.id to it.details.who }

        assertEquals(PageName("Maria Lopez"), names["d1"])
        assertEquals(PageName("Design review"), names["d2"])
    }

    @Test
    fun anActionHasItsTicketAndAFollowUpWhomItIsWith() {
        val action = fact("a1", "commitment", fields = arrayOf("text" to "Test", "who" to "You", "ticket" to "CB-236"))
        val followUp =
            fact(
                "f1",
                "commitment",
                fields = arrayOf("text" to "Ask", "kind" to "follow-up", "with" to "Maria Lopez"),
            )

        val page = page(action, followUp)

        assertEquals(
            "CB-236",
            page.actions
                .single()
                .details.ticket,
        )
        assertEquals(
            PageName("Maria Lopez", "c1"),
            page.followUps
                .single()
                .details.who,
        )
    }

    @Test
    fun anEntryWithNoSuchFieldsHasNoDetails() {
        val action = fact("a1", "commitment", fields = arrayOf("text" to "Test"))
        val question = fact("q1", "question", fields = arrayOf("text" to "Who?"))

        val page = page(action, question)

        assertEquals(PageDetails(), page.actions.single().details)
        assertEquals(PageDetails(), page.questions.single().details)
    }

    @Test
    fun aSourceWithNoToolIsItsTextAlone() {
        val decision = fact("d1", "decision", fields = arrayOf("text" to "Ship", "source" to "A talk in the hall"))

        assertEquals(
            PageSource("", "A talk in the hall"),
            page(decision)
                .decisions
                .single()
                .details.source,
        )
    }

    @Test
    fun aDoneItemHasTheDayItWasStoredInTheComputersZone() {
        fun done(
            id: String,
            storedAt: String,
        ) = MemoryFact(
            id,
            "commitment",
            "commitment",
            JsonObject(mapOf("text" to JsonPrimitive(id), "done" to JsonPrimitive(true))),
            storedAt,
            owner = "p1",
        )
        val open = fact("open", "commitment", fields = arrayOf("text" to "open"))

        val late = done("late", "2026-01-08T23:30:00Z")
        val items = page(done("now", "2026-01-10T07:00:00Z"), late, open, zone = TimeZone.of("UTC+2")).actions

        val byId = items.associateBy { it.id }
        assertTrue(byId.getValue("now").doneToday)
        assertEquals("2026-01-09", byId.getValue("late").doneOn)
        assertFalse(byId.getValue("late").doneToday)
        assertNull(byId.getValue("open").doneOn)
    }

    @Test
    fun workHasTheDayItStartedAndItsTicket() {
        val fields = objectOf("task" to "Test plan", "since" to "2026-01-05", "ticket" to "CB-245")

        val work = page(links = listOf(MemoryLink("c1", "works_on", "p1", fields))).working.single()

        assertEquals("2026-01-05", work.since)
        assertEquals("CB-245", work.ticket)
    }

    @Test
    fun onlyAnIdAloneIsATicket() {
        assertTrue(isTicket("CB-214"))
        assertFalse(isTicket("See CB-214"))
        assertFalse(isTicket("UTF-8 text"))
        assertFalse(isTicket("16 Jan"))
    }

    @Test
    fun aToolHasTheColourOfTheDesignByAnyOfItsNames() {
        assertEquals(0xD97757, toolColorOf("Claude Code"))
        assertEquals(toolColorOf("Claude Code"), toolColorOf("claude-code"))
        assertEquals(0x64748B, toolColorOf("editor"))
    }
}
