package cf.construct.mobile.core.sync

import app.cash.sqldelight.driver.jdbc.sqlite.JdbcSqliteDriver
import cf.construct.mobile.core.connection.ComputerLink
import cf.construct.mobile.core.construct.Settle
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.sql.ConstructDatabase
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.RunStatus
import cf.construct.mobile.core.model.STATE_CLOSED
import cf.construct.mobile.core.model.STATE_OPEN
import cf.construct.mobile.core.model.SuggestionGroup
import cf.construct.mobile.core.model.inGroup
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/**
 * Closing, dismissing and running a suggestion from the phone: the call goes to the computer, and the copy holds what
 * the computer answers, so the page shows it before the next sync.
 */
class SyncSuggestionActsTest {
    private val driver = JdbcSqliteDriver(JdbcSqliteDriver.IN_MEMORY).also { ConstructDatabase.Schema.create(it) }
    private val copy = CopyStore(driver)
    private val computer = FakeComputer().also { it.format = FORMAT_ACT }
    private val engine = SyncEngine(computer, copy, now = { "2026-12-10T12:00:00Z" })
    private val acts = engine.suggestionActs

    private fun item(
        id: String,
        state: String = "open",
    ) = buildJsonObject {
        put("kind", "suggestion")
        put("id", id)
        put("ask", "request")
        put("from", "Maria")
        put("what", "Send the deck $id")
        put("line", "Can you send the deck?")
        put("source", "Slack")
        put("time", "2026-12-10T08:00:00Z")
        put("state", state)
        put(
            "choices",
            buildJsonArray {
                add(
                    buildJsonObject {
                        put("id", "do_it")
                        put("label", "Do it")
                    },
                )
            },
        )
    }

    private suspend fun synced(vararg items: JsonObject) {
        computer.suggestions = items.toList()
        assertEquals(SyncResult.Done, engine.sync())
        computer.requests.clear()
    }

    private fun actCommands() = computer.commands().filter { it.startsWith("sync-suggestion-") }

    @Test
    fun aCopyOfAComputerOfFormat4OffersTheCallsAndOneOfAnOlderFormatOrNoSyncDoesNot() =
        runTest {
            assertFalse(acts.available.first())

            computer.format = FORMAT_ACT - 1
            computer.suggestions = listOf(item("a"))
            engine.sync()
            assertFalse(acts.available.first())

            computer.format = FORMAT_ACT
            engine.sync()
            assertTrue(acts.available.first())
            assertEquals(FORMAT_ACT, copy.syncRecord().computerFormat)
        }

    @Test
    fun closingPutsTheAnswerInTheCopyAtOnceAndTheNextSyncAgrees() =
        runTest {
            synced(item("a"), item("b"))

            assertEquals(Outcome.Ok(Unit), acts.settle("a", Settle.CLOSE))

            assertEquals(
                listOf("""{"cmd":"sync-suggestion-settle","id":"a","state":"closed"}"""),
                computer.asked("sync-suggestion-settle").map { it.toString() },
            )
            assertEquals(listOf(STATE_CLOSED, STATE_OPEN), copy.suggestions().map { it.state })
            // The answer is the whole of what the phone needed: no list was read.
            assertEquals(emptyList(), computer.asked("sync-suggestions"))

            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(listOf(STATE_CLOSED, STATE_OPEN), copy.suggestions().map { it.state })
        }

    @Test
    fun dismissingTakesTheSuggestionOutOfTheCopyAndLeavesTheOthers() =
        runTest {
            synced(item("a"), item("b"))

            assertEquals(Outcome.Ok(Unit), acts.settle("a", Settle.DISMISS))

            assertEquals(
                listOf("""{"cmd":"sync-suggestion-settle","id":"a","state":"dismissed"}"""),
                computer.asked("sync-suggestion-settle").map { it.toString() },
            )
            assertEquals(listOf("b"), copy.suggestions().map { it.id })
        }

    @Test
    fun runningAnOptionMovesTheSuggestionToInProgressWithoutWaitingForTheEnd() =
        runTest {
            synced(item("a"))

            assertEquals(Outcome.Ok(Unit), acts.run("a", "do_it"))

            assertEquals(
                listOf("""{"cmd":"sync-suggestion-run","id":"a","option":"do_it"}"""),
                computer.asked("sync-suggestion-run").map { it.toString() },
            )
            val held = copy.suggestions()
            assertEquals(listOf("a"), held.inGroup(SuggestionGroup.IN_PROGRESS).map { it.id })
            assertEquals(RunStatus.RUNNING, assertNotNull(held.single().run).status)
        }

    @Test
    fun aComputerOfAnOlderFormatIsNotAskedAndTheReasonSaysItNeedsAnUpdate() =
        runTest {
            computer.format = FORMAT_ACT - 1
            synced(item("a"))

            assertEquals(Outcome.Failed(COMPUTER_OLD), acts.settle("a", Settle.CLOSE))
            assertEquals(Outcome.Failed(COMPUTER_OLD), acts.run("a", "do_it"))
            assertEquals(emptyList(), actCommands())
        }

    @Test
    fun aPhoneThatHasNotSyncedYetAsksNothing() =
        runTest {
            assertEquals(Outcome.Failed(COMPUTER_OLD), acts.settle("a", Settle.DISMISS))
            assertEquals(emptyList(), computer.requests)
        }

    @Test
    fun aSuggestionThatIsNotOpenAnyMoreMakesThePhoneReadTheListAgain() =
        runTest {
            synced(item("a"), item("b"))
            // The computer dismissed "a" on its own screen, and the phone has not synced since.
            computer.suggestions = listOf(item("b"))

            assertEquals(Outcome.Failed("it is not open any more"), acts.settle("a", Settle.CLOSE))

            assertEquals(listOf("b"), copy.suggestions().map { it.id })
            assertEquals(1, computer.asked("sync-suggestions").size)
        }

    @Test
    fun aRunGoingOnTheComputerIsTold() =
        runTest {
            synced(item("a"))
            computer.refuseAct = { "busy" }

            assertEquals(Outcome.Failed("a run is going on it"), acts.settle("a", Settle.DISMISS))
            assertEquals(1, computer.asked("sync-suggestions").size)
        }

    @Test
    fun aRefusalTheListIsNotBehindForLeavesTheCopyAndReadsNothing() =
        runTest {
            synced(item("a"))
            computer.refuseAct = { "no folder" }

            assertEquals(Outcome.Failed("your computer knows no folder to run it in"), acts.run("a", "do_it"))
            assertEquals(emptyList(), computer.asked("sync-suggestions"))
            assertEquals(listOf(STATE_OPEN), copy.suggestions().map { it.state })

            computer.refuseAct = { "something new" }
            assertEquals(Outcome.Failed("your computer could not do it"), acts.run("a", "do_it"))
        }

    @Test
    fun aComputerThatCannotBeReachedIsTold() =
        runTest {
            synced(item("a"))
            computer.missed = ComputerLink.Unreachable

            assertEquals(Outcome.Failed("your computer is not reachable"), acts.settle("a", Settle.CLOSE))

            computer.missed = ComputerLink.NoNetwork
            assertEquals(Outcome.Failed("this phone has no network connection"), acts.settle("a", Settle.CLOSE))
            assertEquals(listOf(STATE_OPEN), copy.suggestions().map { it.state })
        }

    @Test
    fun aChannelLostBeforeTheAnswerIsAFailureAndNeverAChange() =
        runTest {
            synced(item("a"))
            computer.dropAnswer = { it["cmd"] == JsonPrimitive("sync-suggestion-settle") }

            assertEquals(Outcome.Failed("your computer is not reachable"), acts.settle("a", Settle.DISMISS))
            // The computer may have done it; the next sync brings what it has, the copy is not changed by a guess.
            assertEquals(listOf("a"), copy.suggestions().map { it.id })
        }
}
