package cf.construct.mobile.core.construct

import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.valueOrNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import kotlinx.datetime.LocalDate
import kotlinx.datetime.TimeZone
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.time.Instant

class MemorySampleTest {
    private val now = Instant.parse("2026-12-07T12:00:00Z")
    private val zone = TimeZone.UTC

    @Test
    fun listsTheThingsOfTheDesignInWorkAndInPersonalLife() {
        val facts = MemorySample.profile(now, zone).facts.filter { it.owner == null }

        assertEquals(33, facts.count { it.space == "work" })
        assertEquals(9, facts.count { it.space == "personal" })
        assertEquals(facts.size, facts.map { it.factId }.toSet().size)
    }

    @Test
    fun everyFinishedStepBelongsToAThingAndNoLinkPointsAtNothing() {
        val sample = MemorySample.profile(now, zone)
        val ids = sample.facts.map { it.factId }.toSet()

        sample.facts.filter { it.owner != null }.forEach { assertTrue(it.owner in ids) }
        sample.learned.forEach { assertTrue(it.factId in ids) }
        sample.links.forEach {
            assertTrue(it.from in ids)
            assertTrue(it.to in ids)
        }
    }

    @Test
    fun theProjectThePersonAndTheCompanyOfTheDesignHaveFullPages() {
        val sample = MemorySample.profile(now, zone)
        val ids = sample.facts.map { it.factId }.toSet()
        val owned = sample.facts.filter { it.owner == "p-q1-roadmap" }.map { it.entityKind }

        assertTrue("commitment" in owned && "question" in owned)
        sample.learned.forEach { assertTrue(it.factId in ids) }
        listOf("p-q1-roadmap", "c-maria", "co-recallio").forEach { thing ->
            assertTrue(sample.links.any { it.from == thing }, thing)
            assertTrue(sample.learned.any { it.factId == thing }, thing)
        }
    }

    @Test
    fun theFakeShowsTheExampleProfileWhenAsked() =
        runTest {
            val construct = FakeConstruct(TestScope(testScheduler))

            construct.useExampleProfile()

            val shown = construct.memoryFacts.first().valueOrNull()
            assertEquals(MemorySample.VERSION, shown?.version)
            assertEquals(MemorySample.profile(now, zone).facts.size, shown?.facts?.size)
        }

    @Test
    fun theExampleComputerHasSentNoTimeTrackerYet() =
        runTest {
            val construct = FakeConstruct(TestScope(testScheduler))
            val before = construct.getTimeTracker(TrackerSpan.WEEK, "2026-12-07")

            construct.useExampleProfile()

            assertTrue(before is Outcome.Ok)
            assertTrue(construct.getTimeTracker(TrackerSpan.WEEK, "2026-12-07") is Outcome.Failed)
        }

    @Test
    fun theOnboardingProjectHasWhatThePrototypeShows() {
        val sample = MemorySample.profile(now, zone)
        val owned = sample.facts.filter { it.owner == "p-onboarding" }.groupBy { it.entityKind }
        val commitments = owned["commitment"].orEmpty().groupBy { it.text("kind") }

        assertEquals(5, owned["decision"]?.size)
        assertEquals(8, commitments["action"]?.size)
        assertEquals(4, commitments["promise"]?.size)
        assertEquals(3, commitments["follow-up"]?.size)
        assertEquals(4, owned["metric"]?.size)
        assertEquals(3, owned["question"]?.size)
        // Due days are counted from today, as in the prototype: "Send the interview script" was due yesterday.
        val script = commitments.getValue("action").single { it.text("text").startsWith("Send the interview script") }
        assertEquals("2026-12-06", script.text("due"))
        val working = sample.links.filter { it.link == "works_on" && it.to == "p-onboarding" }.map { it.from }
        assertEquals(setOf("c-priya", "c-daniel", "c-tom", "c-maria"), working.toSet())
        assertEquals(
            listOf("Claude Code" to 18L, "Zulip" to 42L, "Outlook" to 9L, "YouTrack" to 12L),
            sample.learned.filter { it.factId == "p-onboarding" }.map { it.tool to it.count },
        )
    }

    @Test
    fun fiveItemsAreOverdueAsInThePrototype() {
        val today = LocalDate.parse("2026-12-07")
        val late =
            MemorySample.profile(now, zone).facts.filter { fact ->
                val due = fact.text("due")
                fact.entityKind == "commitment" && due.isNotEmpty() && LocalDate.parse(due) < today
            }

        assertEquals(5, late.size)
    }

    private fun MemoryFact.text(key: String): String =
        ((value as? JsonObject)?.get(key) as? JsonPrimitive)?.content.orEmpty()
}
