package cf.construct.mobile.core.sync

import app.cash.sqldelight.driver.jdbc.sqlite.JdbcSqliteDriver
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.FORMAT_TYPES
import cf.construct.mobile.core.database.FORMAT_WORDS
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

/** The same presses with a computer that takes them as objects of a type. */
class SyncActsAsObjectsTest : SyncActsCases(FORMAT_TYPES) {
    @Test
    fun aPressGoesAsAnObjectOfItsTypeWithTheIdOfThePress() =
        runTest {
            synced("a")
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.RUN, "do_it"), "t1", press = "p1")
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(
                """{"cmd":"sync-put","type":"$ACTION_TYPE","id":"p1",""" +
                    """"body":{"suggestion":"a","act":"run","option":"do_it"}}""",
                computer.asked("sync-put").single().toString(),
            )
        }

    @Test
    fun aPressFromBeforeTheIdsGoesByTheOlderCommand() =
        runTest {
            synced("a")
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.RUN, "do_it"), "t1", press = "")
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(0, computer.asked("sync-put").size)
            assertEquals(1, computer.asked("sync-suggestion-run").size)
            assertTrue(copy.suggestionActs().isEmpty())
        }

    @Test
    fun anAnswerThePhoneCannotReadTakesThePressAndLeavesTheCard() =
        runTest {
            for (answer in listOf(PutAnswer.Unread, PutAnswer.Taken("another type", null))) {
                synced("a")
                copy.requestSuggestionAct("a", SuggestionAct(ActKind.RUN, "do_it"), "t1")
                val actions = SuggestionActions(copy)
                assertTrue(actions.answered(actions.waiting().single(), answer))
                assertTrue(copy.suggestionActs().isEmpty())
                assertEquals(listOf("a"), copy.suggestions().map { it.id })
                // The list says what the computer did with it.
                assertNull(copy.typeToken(CARD_TYPE))
            }
        }
}

/** The presses with a computer that takes each by its own command. */
class SyncActsTest : SyncActsCases(FORMAT_WORDS) {
    @Test
    fun aRunAndADismissGoToAComputerFromBeforeTheWords() =
        runTest {
            for (format in 4..5) {
                computer.format = format
                synced("run$format", "drop$format")
                copy.requestSuggestionAct("run$format", SuggestionAct(ActKind.RUN, "do_it"), "t1")
                copy.requestSuggestionAct("drop$format", SuggestionAct(ActKind.DISMISS), "t2")
                assertEquals(SyncResult.Done, engine.sync())
                assertTrue(copy.suggestionActs().isEmpty())
                assertEquals(
                    listOf("run$format" to RunStatus.RUNNING),
                    copy.suggestions().map { it.id to it.run?.status },
                )
            }
        }
}

/** A press on a suggestion waits on the phone, goes to the computer once, and comes back as state. */
abstract class SyncActsCases(
    private val format: Int,
) {
    private val driver = JdbcSqliteDriver(JdbcSqliteDriver.IN_MEMORY).also { ConstructDatabase.Schema.create(it) }
    protected val copy = CopyStore(driver)
    protected val computer = FakeComputer().also { it.format = format }
    protected val engine = SyncEngine(computer, copy, now = { "2026-12-12T12:00:00Z" })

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

    private fun commands() = computer.told.map { it["cmd"].toString().trim('"') }

    protected suspend fun synced(vararg ids: String) {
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
    fun anItemThatIsBeingAddedWaitsWithItsPressAndTheOthersGoOn() =
        runTest {
            synced("a", "b")
            computer.adding += "a"
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.RUN, "add_item"), "t1")
            copy.requestSuggestionAct("b", SuggestionAct(ActKind.DISMISS), "t2")
            assertEquals(SyncResult.Done, engine.sync())

            val waiting = copy.suggestionActs().single()
            assertEquals("a", waiting.suggestionId)
            assertNull(waiting.refused)
            assertEquals(listOf("a"), copy.suggestions().map { it.id })

            computer.adding.clear()
            assertEquals(SyncResult.Done, engine.sync())
            assertTrue(copy.suggestionActs().isEmpty())
        }

    @Test
    fun anItemThatWasNotKeptIsRefusedAndNotSentAgain() =
        runTest {
            synced("a")
            computer.actError = "not kept"
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.RUN, "add_item"), "t1")
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals("not kept", copy.suggestionActs().single().refused)

            computer.actError = null
            val sent = commands().count { it == "sync-suggestion-run" }
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(sent, commands().count { it == "sync-suggestion-run" })
            assertEquals("not kept", copy.suggestionActs().single().refused)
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

    @Test
    fun aRunThatEndsAsTheOneBeforeItDoesNotStayRunningOnThePhone() =
        runTest {
            synced("a")
            val before = computer.suggestions
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.RUN, "do_it"), "t1")
            // The answer says that it runs, and then the list is again what it was, with the token it had.
            computer.beforeAnswer = { command ->
                if (command == "sync-check" && "sync-suggestion-run" in commands()) computer.suggestions = before
            }
            assertEquals(SyncResult.Done, engine.sync())
            assertNull(copy.suggestions().single().run)
        }

    @Test
    fun aPressOnACardThatIsGoneBringsTheListAtOnce() =
        runTest {
            synced("a")
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.RUN, "do_it"), "t1")
            // The person dismissed it on the computer after the check of this sync.
            computer.beforeAnswer = { if (it != "sync-check") computer.suggestions = emptyList() }
            assertEquals(SyncResult.Done, engine.sync())
            assertTrue(copy.suggestions().isEmpty())
        }

    @Test
    fun aPressKeepsItsIdWhenTheComputerChangesItsFormatBetweenTwoTries() =
        runTest {
            synced("a")
            copy.requestSuggestionAct("a", SuggestionAct(ActKind.RUN, "do_it"), "t1", press = "p1")
            computer.dropAnswer = { it["cmd"].toString().contains("sync-suggestion-run") }
            assertTrue(engine.sync() is SyncResult.Missed)

            computer.dropAnswer = { false }
            computer.format = if (format == FORMAT_TYPES) FORMAT_WORDS else FORMAT_TYPES
            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(1, computer.asked("sync-put").size)
            assertEquals(1, computer.asked("sync-suggestion-run").size)
            assertEquals(listOf("\"p1\"", "\"p1\""), sent("sync-suggestion-run").map { it["press"].toString() })
            assertTrue(copy.suggestionActs().isEmpty())
        }

    private val reply = SuggestionAct(ActKind.REPLY, words = "Name the author")

    private fun sent(command: String) = computer.told.filter { it["cmd"].toString().trim('"') == command }

    @Test
    fun theWordsOfThePersonAreSentWithTheIdOfThePress() =
        runTest {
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
            assertEquals(format, copy.syncRecord().computerFormat)
        }

    @Test
    fun anAnswerThatWasLostIsAskedForAgainWithTheSameIdAndANewPressHasAnother() =
        runTest {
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
