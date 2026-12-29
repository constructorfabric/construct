package cf.construct.mobile.core.sync

import app.cash.sqldelight.driver.jdbc.sqlite.JdbcSqliteDriver
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.sql.ConstructDatabase
import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.RunStatus
import cf.construct.mobile.core.model.SuggestionAct
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** A press on a suggestion waits on the phone, goes to the computer once, and comes back as state. */
class SyncActsTest {
    private val driver = JdbcSqliteDriver(JdbcSqliteDriver.IN_MEMORY).also { ConstructDatabase.Schema.create(it) }
    private val copy = CopyStore(driver)
    private val computer = FakeComputer().also { it.format = 4 }
    private val engine = SyncEngine(computer, copy, now = { "2026-12-12T12:00:00Z" })

    private fun item(id: String) =
        buildJsonObject {
            put("kind", "suggestion")
            put("id", id)
            put("what", "Send the deck $id")
            put("state", "open")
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

    private fun commands() = computer.requests.map { it["cmd"].toString().trim('"') }

    private suspend fun synced(vararg ids: String) {
        computer.suggestions = ids.map(::item)
        assertEquals(SyncResult.Done, engine.sync())
    }

    @Test
    fun aRunPressedOnThePhoneIsSentAndTheComputersAnswerComesBackInTheList() =
        runTest {
            synced("a", "b")
            assertTrue(copy.requestSuggestionAct("a", SuggestionAct(ActKind.RUN, "do_it"), "t1"))
            // Nothing is sent until a sync.
            assertEquals(1, copy.suggestionActs().size)

            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(1, commands().count { it == "sync-suggestion-run" })
            assertTrue(copy.suggestionActs().isEmpty())
            assertEquals(
                RunStatus.RUNNING,
                copy
                    .suggestions()
                    .first { it.id == "a" }
                    .run
                    ?.status,
            )
            assertNull(copy.suggestions().first { it.id == "b" }.run)
        }

    @Test
    fun whatTheComputerTookShowsAlsoWhenTheRestOfTheSyncIsLost() =
        runTest {
            synced("a", "b", "c")
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.RUN, "do_it"), "t1")
            copy.requestSuggestionAct("b", SuggestionAct(ActKind.DISMISS), "t2")
            // The check and the two presses are answered, and nothing after them.
            computer.lostAfter = computer.requests.size + 3

            assertTrue(engine.sync() is SyncResult.Missed)

            assertTrue(copy.suggestionActs().isEmpty())
            // In the order the computer lists them, and not as if nothing had been pressed.
            assertEquals(
                listOf("a" to RunStatus.RUNNING, "c" to null),
                copy.suggestions().map { it.id to it.run?.status },
            )
        }

    @Test
    fun aCloseAndADismissAreSentAndTheDismissedOneLeavesTheList() =
        runTest {
            synced("a", "b")
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.CLOSE), "t1")
            copy.requestSuggestionAct("b", SuggestionAct(ActKind.DISMISS), "t2")

            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(2, commands().count { it == "sync-suggestion-settle" })
            assertEquals(listOf("a"), copy.suggestions().map { it.id })
            assertEquals("closed", copy.suggestions().single().state)
            assertTrue(copy.suggestionActs().isEmpty())
        }

    @Test
    fun aPressWaitsWhileTheComputerIsOffAndGoesOnceAtTheNextSync() =
        runTest {
            synced("a")
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.RUN, "do_it"), "t1")
            computer.lostAfter = computer.requests.size

            assertTrue(engine.sync() is SyncResult.Missed)
            assertEquals(1, copy.suggestionActs().size)

            computer.lostAfter = null
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(1, commands().count { it == "sync-suggestion-run" })
            assertTrue(copy.suggestionActs().isEmpty())
        }

    @Test
    fun aComputerThatCannotTakeItKeepsThePressWaitingAndSendsNoneOfItsFormatBefore4() =
        runTest {
            computer.format = 3
            synced("a")
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.CLOSE), "t1")

            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(0, commands().count { it == "sync-suggestion-settle" })
            assertEquals(1, copy.suggestionActs().size)
        }

    @Test
    fun aRefusalStaysOnThePhoneWithItsReasonAndIsNotSentAgain() =
        runTest {
            synced("a")
            computer.actError = "no folder"
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.RUN, "do_it"), "t1")

            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(SyncResult.Done, engine.sync())

            assertEquals("no folder", copy.suggestionActs().single().refused)
            assertEquals(1, commands().count { it == "sync-suggestion-run" })

            // A new press clears the refusal and is sent.
            computer.actError = null
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.RUN, "do_it"), "t2")
            assertNull(copy.suggestionActs().single().refused)
            assertEquals(SyncResult.Done, engine.sync())
            assertTrue(copy.suggestionActs().isEmpty())
        }

    @Test
    fun aBusyComputerKeepsThePressForALaterSyncAndAnErasingOneCutsTheSync() =
        runTest {
            synced("a")
            computer.actError = "cannot write"
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.CLOSE), "t1")
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(1, copy.suggestionActs().size)
            assertNull(copy.suggestionActs().single().refused)

            computer.actError = "erasing"
            assertEquals(SyncResult.Cut, engine.sync())
            assertEquals(1, copy.suggestionActs().size)
        }

    @Test
    fun aPressOnASuggestionTheCopyDoesNotHoldIsNotWritten() =
        runTest {
            synced("a")
            assertEquals(false, copy.requestSuggestionAct("zzz", SuggestionAct(ActKind.CLOSE), "t1"))
            assertTrue(copy.suggestionActs().isEmpty())
        }

    @Test
    fun aPressOnASuggestionTheComputerNoLongerListsGoesWithIt() =
        runTest {
            synced("a", "b")
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.CLOSE), "t1")
            computer.suggestions = listOf(item("b"))
            computer.lostAfter = null
            computer.actError = "cannot write"

            assertEquals(SyncResult.Done, engine.sync())

            assertTrue(copy.suggestionActs().isEmpty())
        }

    @Test
    fun aComputerThatDidItAndLostTheAnswerIsAskedAgainAndTheAnswerCountsAsTaken() =
        runTest {
            synced("a")
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.CLOSE), "t1")
            computer.dropAnswer = { it["cmd"].toString().contains("sync-suggestion-settle") }

            assertTrue(engine.sync() is SyncResult.Missed)
            // The computer closed it; the phone does not know, so the press waits.
            assertEquals(1, copy.suggestionActs().size)

            computer.dropAnswer = { false }
            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(2, commands().count { it == "sync-suggestion-settle" })
            assertTrue(copy.suggestionActs().isEmpty())
            assertEquals("closed", copy.suggestions().single().state)
        }

    @Test
    fun aRunTheComputerStartedBeforeLosingTheAnswerIsNotRefusedWhenAskedAgain() =
        runTest {
            synced("a")
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.RUN, "do_it"), "t1")
            computer.dropAnswer = { it["cmd"].toString().contains("sync-suggestion-run") }
            assertTrue(engine.sync() is SyncResult.Missed)

            computer.dropAnswer = { false }
            computer.actError = "busy"
            assertEquals(SyncResult.Done, engine.sync())

            assertTrue(copy.suggestionActs().isEmpty())
        }

    @Test
    fun noOpenSuggestionAndBusyCountAsTakenAndShowNoRefusal() =
        runTest {
            synced("a", "b")
            computer.actError = "no open suggestion"
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.DISMISS), "t1")
            assertEquals(SyncResult.Done, engine.sync())
            assertTrue(copy.suggestionActs().isEmpty())

            computer.actError = "busy"
            copy.requestSuggestionAct("b", SuggestionAct(ActKind.RUN, "do_it"), "t2")
            assertEquals(SyncResult.Done, engine.sync())
            assertTrue(copy.suggestionActs().isEmpty())
        }

    private val reply = SuggestionAct(ActKind.REPLY, words = "Name the author")

    private fun sent(command: String) = computer.requests.filter { it["cmd"].toString().trim('"') == command }

    @Test
    fun theWordsOfThePersonAreSentWithTheIdOfThePress() =
        runTest {
            computer.format = 6
            synced("a", "b", "c")
            copy.requestSuggestionAct("a", reply, "t1", press = "p1")
            copy.requestSuggestionAct("b", SuggestionAct(ActKind.INSTRUCT, words = "Ask Tobias"), "t2", press = "p2")
            copy.requestSuggestionAct("c", SuggestionAct(ActKind.RUN, "do_it"), "t3", press = "p3")

            assertEquals(SyncResult.Done, engine.sync())

            val a = sent("sync-suggestion-reply").single()
            assertEquals("""{"cmd":"sync-suggestion-reply","id":"a","reply":"Name the author","press":"p1"}""", "$a")
            val b = sent("sync-suggestion-instruct").single()
            assertEquals(
                """{"cmd":"sync-suggestion-instruct","id":"b","instruction":"Ask Tobias","press":"p2"}""",
                "$b",
            )
            assertEquals("\"p3\"", sent("sync-suggestion-run").single()["press"].toString())
            assertTrue(copy.suggestionActs().isEmpty())
            assertEquals(6, copy.syncRecord().computerFormat)
        }

    @Test
    fun anAnswerThatWasLostIsAskedForAgainWithTheSameIdAndANewPressHasAnother() =
        runTest {
            computer.format = 6
            synced("a")
            copy.requestSuggestionAct("a", reply, "t1")
            computer.dropAnswer = { it["cmd"].toString().contains("sync-suggestion-reply") }
            assertTrue(engine.sync() is SyncResult.Missed)
            computer.dropAnswer = { false }
            assertEquals(SyncResult.Done, engine.sync())
            copy.requestSuggestionAct("a", reply, "t2")
            assertEquals(SyncResult.Done, engine.sync())

            val ids = sent("sync-suggestion-reply").map { it["press"].toString() }
            assertEquals(3, ids.size)
            assertEquals(ids[0], ids[1])
            assertEquals(2, ids.toSet().size)
        }

    @Test
    fun anOlderComputerGetsNoWordsAndNoIdItDoesNotKnow() =
        runTest {
            computer.format = 5
            synced("a", "b")
            copy.requestSuggestionAct("a", reply, "t1")
            copy.requestSuggestionAct("b", SuggestionAct(ActKind.RUN, "do_it"), "t2")

            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(0, sent("sync-suggestion-reply").size)
            assertNull(sent("sync-suggestion-run").single()["press"])
            assertEquals(listOf("a"), copy.suggestionActs().map { it.suggestionId })
        }

    @Test
    fun wordsAreNotDroppedForARunOfSomebodyElseNorForASuggestionThatIsClosed() =
        runTest {
            computer.format = 6
            synced("a")
            for (reason in listOf(
                "busy",
                "no open suggestion",
                "reply elsewhere",
                "no run to reply to",
                "has option",
            )) {
                computer.actError = reason
                copy.requestSuggestionAct("a", reply, "t1")
                assertEquals(SyncResult.Done, engine.sync())
                val waiting = copy.suggestionActs().single()
                assertEquals(reason, waiting.refused)
                assertEquals(reply, waiting.act)
            }
        }

    @Test
    fun wordsThatDoNotFitALineAreRefusedOnThePhoneAndCutNoSync() =
        runTest {
            computer.format = 6
            synced("a")
            copy.requestSuggestionAct("a", reply.copy(words = "\u0001".repeat(4000)), "t1")
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(0, sent("sync-suggestion-reply").size)
            assertEquals("invalid sync request", copy.suggestionActs().single().refused)

            // The longest words of any script do fit.
            copy.requestSuggestionAct("a", reply.copy(words = "\u4E2D".repeat(4000)), "t2")
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(1, sent("sync-suggestion-reply").size)
        }
}
