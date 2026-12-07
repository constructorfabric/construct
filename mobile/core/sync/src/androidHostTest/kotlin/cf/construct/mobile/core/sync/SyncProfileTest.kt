package cf.construct.mobile.core.sync

import app.cash.sqldelight.driver.jdbc.sqlite.JdbcSqliteDriver
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.sql.ConstructDatabase
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/** What a sync copies of the computer's linked profile: its things, links and sources, and the old facts. */
class SyncProfileTest {
    private val driver = JdbcSqliteDriver(JdbcSqliteDriver.IN_MEMORY).also { ConstructDatabase.Schema.create(it) }
    private val copy = CopyStore(driver)
    private val computer = FakeComputer()
    private val engine = SyncEngine(computer, copy, now = { "2026-11-10T12:00:00Z" })

    @Test
    fun aThingInAShapeThePhoneDoesNotKnowIsLeftOutAndTheOthersStay() =
        runTest {
            computer.facts =
                listOf(
                    fact("f1"),
                    fact("f2", kind = "mood"),
                    buildJsonObject {
                        put("kind", "thing")
                        put("id", "f3")
                    },
                    fact("f4"),
                )
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(listOf("f1", "f2", "f4"), copy.facts().facts.map { it.factId })
        }

    @Test
    fun theOldFactsOfAComputerAreNotKeptButItsProfileIs() =
        runTest {
            computer.facts =
                listOf(
                    oldFact("old1"),
                    fact("t1"),
                    fact("t2"),
                    oldFact("old2"),
                    link("t1", "t2"),
                    link("t1", "gone"),
                    learned("t2", "editor", 3),
                    learned("gone", "editor", 1),
                )
            assertEquals(SyncResult.Done, engine.sync())
            val profile = copy.facts()
            assertEquals(listOf("t1", "t2"), profile.facts.map { it.factId })
            // A link or a source that names a thing the copy does not hold is left out.
            assertEquals(listOf("t1" to "t2"), profile.links.map { it.from to it.to })
            assertEquals(listOf("t2" to 3L), profile.learned.map { it.factId to it.count })
        }

    @Test
    fun aComputerThatSendsNoThingsHasItsOldFactsKeptAsThings() =
        runTest {
            computer.facts = listOf(oldFact("old1"), oldFact("old2"))
            assertEquals(SyncResult.Done, engine.sync())
            val things = copy.facts().facts
            assertEquals(listOf("old1", "old2"), things.map { it.factId })
            assertEquals("skill", things.first().entityKind)
            assertNotNull(copy.syncRecord().factsToken)
        }

    @Test
    fun theLastCountOfTheMemoryStepIsTheThingsTheCopyKeeps() =
        runTest {
            computer.facts =
                listOf(oldFact("old1"), fact("t1"), fact("t2"), link("t1", "t2"), learned("t1", "editor", 1))
            val seen = mutableListOf<StepProgress>()
            engine.sync { seen += it }
            val memory = seen.filter { it.step == SyncStep.MEMORY }
            assertEquals(StepProgress(SyncStep.MEMORY, 2, 2, done = true), memory.last())
            // The count rises with the pages to the same number: the old fact, the link and the source add nothing.
            val counts = memory.map { it.copied }
            assertEquals(counts.sorted(), counts)
            assertTrue(1 in counts, "the things are counted as their pages come")
        }

    @Test
    fun theMemoryStepOfAComputerThatSendsNoThingsCountsItsOldFacts() =
        runTest {
            computer.facts = listOf(oldFact("old1"), oldFact("old2"), oldFact("old3"))
            val seen = mutableListOf<StepProgress>()
            engine.sync { seen += it }
            val last = seen.last { it.step == SyncStep.MEMORY }
            assertEquals(StepProgress(SyncStep.MEMORY, 3, 3, done = true), last)
        }

    @Test
    fun aThingKeepsItsSpaceItsOwnerAndThatItWasCut() =
        runTest {
            computer.facts =
                listOf(
                    buildJsonObject {
                        put("kind", "thing")
                        put("id", "c1")
                        put("entity_kind", "commitment")
                        put("property", "commitment")
                        put("value", "{\"title\":\"A very long")
                        put("time", "2026-11-01T10:00:00Z")
                        put("space", "work")
                        put("owner", "p1")
                        put("cut", true)
                    },
                )
            engine.sync()
            val thing = copy.facts().facts.single()
            assertEquals("work", thing.space)
            assertEquals("p1", thing.owner)
            assertTrue(thing.cut)
        }
}
