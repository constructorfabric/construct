package cf.construct.mobile.core.construct

import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.valueOrNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.time.Instant

class MemorySampleTest {
    private val now = Instant.parse("2026-12-07T12:00:00Z")

    @Test
    fun listsTheThingsOfTheDesignInWorkAndInPersonalLife() {
        val facts = MemorySample.profile(now).facts.filter { it.owner == null }

        assertEquals(33, facts.count { it.space == "work" })
        assertEquals(9, facts.count { it.space == "personal" })
        assertEquals(facts.size, facts.map { it.factId }.toSet().size)
    }

    @Test
    fun everyFinishedStepBelongsToAThingAndNoLinkPointsAtNothing() {
        val sample = MemorySample.profile(now)
        val ids = sample.facts.map { it.factId }.toSet()

        sample.facts.filter { it.entityKind == "commitment" }.forEach { assertTrue(it.owner in ids) }
        sample.links.forEach {
            assertTrue(it.from in ids)
            assertTrue(it.to in ids)
        }
    }

    @Test
    fun theProjectThePersonAndTheCompanyOfTheDesignHaveFullPages() {
        val sample = MemorySample.profile(now)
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
            assertEquals(MemorySample.profile(now).facts.size, shown?.facts?.size)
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
}
