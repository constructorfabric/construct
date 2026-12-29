package cf.construct.mobile.core.sync

import app.cash.sqldelight.driver.jdbc.sqlite.JdbcSqliteDriver
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.FORMAT_TYPES
import cf.construct.mobile.core.database.sql.ConstructDatabase
import cf.construct.mobile.core.model.RunStatus
import cf.construct.mobile.core.model.SuggestionAsk
import cf.construct.mobile.core.model.SuggestionGroup
import cf.construct.mobile.core.model.inGroup
import cf.construct.mobile.core.model.newCount
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The suggestions the computer sends, as the copy on the phone keeps them and the page reads them. */
abstract class SyncSuggestionsCases(
    private val format: Int,
) {
    private val driver = JdbcSqliteDriver(JdbcSqliteDriver.IN_MEMORY).also { ConstructDatabase.Schema.create(it) }
    private val copy = CopyStore(driver)
    private val computer = FakeComputer().also { it.format = format }
    private val listing = if (format < FORMAT_TYPES) "sync-suggestions" else "sync-objects"
    private val engine = SyncEngine(computer, copy, now = { "2026-12-08T12:00:00Z" })

    private fun suggestionItem(
        id: String,
        state: String = "open",
        run: JsonObject? = null,
    ) = buildJsonObject {
        put("kind", "suggestion")
        put("id", id)
        put("ask", "request")
        put("from", "Maria")
        put("what", "Send the deck $id")
        put("line", "Can you send the deck?")
        put("source", "Slack")
        put("time", "2026-12-08T08:00:00Z")
        put("quote", "Can you send the deck before Friday?")
        put("state", state)
        put(
            "choices",
            buildJsonArray {
                add(
                    buildJsonObject {
                        put("id", "do_it")
                        put("label", "Do it")
                        put("does", "Writes the answer")
                    },
                )
                add(buildJsonObject { put("id", "dismiss") })
            },
        )
        put("links", buildJsonArray { add(buildJsonObject { put("id", "t1") }) })
        put(
            "facts",
            buildJsonArray {
                add(
                    buildJsonObject {
                        put("kind", "Project")
                        put("name", "Atlas")
                        put("link", "")
                    },
                )
            },
        )
        if (run != null) put("run", run)
    }

    /** What the computer sends for a card too big for one line: only the id and the state, and `cut`. */
    private fun cutItem(
        id: String,
        state: String,
    ) = buildJsonObject {
        put("kind", "suggestion")
        put("id", id)
        put("state", state)
        put("cut", true)
    }

    private fun runItem(status: String) =
        buildJsonObject {
            put("status", status)
            put("option", "do_it")
            put("message", "Reading the thread")
            put("skills", JsonArray(listOf(JsonPrimitive("mail"))))
            put("began", true)
            put("reply_failed", "The agent lost the session")
        }

    @Test
    fun theSuggestionsOfTheComputerAreCopiedInItsOrderAndSplitIntoTheThreeLists() =
        runTest {
            computer.suggestions =
                listOf(
                    suggestionItem("a"),
                    suggestionItem("b", run = runItem("running")),
                    suggestionItem("c", state = "closed", run = runItem("done")),
                    suggestionItem("d", run = runItem("failed")),
                )

            assertEquals(SyncResult.Done, engine.sync())

            val held = copy.suggestions()
            assertEquals(listOf("a", "b", "c", "d"), held.map { it.id })
            assertEquals(listOf("a", "d"), held.inGroup(SuggestionGroup.NEW).map { it.id })
            assertEquals(listOf("b"), held.inGroup(SuggestionGroup.IN_PROGRESS).map { it.id })
            assertEquals(listOf("c"), held.inGroup(SuggestionGroup.DONE).map { it.id })
            assertEquals(2, held.newCount())
            // The computer gives two items to a page, so four are read in two asks.
            assertEquals(2, computer.asked(listing).size)
            assertEquals(
                if (format < FORMAT_TYPES) "suggestions-${computer.suggestions.hashCode()}" else null,
                copy.syncRecord().suggestionsToken,
            )
        }

    @Test
    fun aSuggestionKeepsEveryFieldTheCardShows() =
        runTest {
            computer.suggestions = listOf(suggestionItem("a", run = runItem("running")))

            assertEquals(SyncResult.Done, engine.sync())

            val card = copy.suggestions().single()
            assertEquals(SuggestionAsk.REQUEST, card.ask)
            assertEquals("Maria", card.from)
            assertEquals("Send the deck a", card.what)
            assertEquals("Slack", card.source)
            assertEquals("Can you send the deck before Friday?", card.quote)
            // A choice with no label, and a link with no name, are not in a shape the phone knows: the card stays.
            assertEquals(listOf("do_it"), card.choices.map { it.id })
            assertEquals("Writes the answer", card.choices.single().does)
            assertTrue(card.links.isEmpty())
            assertEquals(true, card.run?.sessionBegan)
            assertEquals("The agent lost the session", card.run?.replyFailed)
            assertEquals("Atlas", card.facts.single().name)
            val run = checkNotNull(card.run)
            assertEquals(RunStatus.RUNNING, run.status)
            assertEquals("Reading the thread", run.message)
            assertEquals(listOf("mail"), run.skills)
        }

    @Test
    fun aChangeOnTheComputerReplacesTheListAndASyncThatFindsNothingNewAsksNothing() =
        runTest {
            computer.suggestions = listOf(suggestionItem("a"), suggestionItem("b"))
            assertEquals(SyncResult.Done, engine.sync())
            computer.requests.clear()

            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(listOf("sync-check"), computer.commands())

            computer.suggestions = listOf(suggestionItem("b", run = runItem("running")))
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(listOf("b"), copy.suggestions().map { it.id })
            assertEquals(
                RunStatus.RUNNING,
                copy
                    .suggestions()
                    .single()
                    .run
                    ?.status,
            )
        }

    @Test
    fun aComputerWithNoSuggestionsToGiveLeavesTheCopyAsItWasAndIsNotAsked() =
        runTest {
            computer.suggestions = listOf(suggestionItem("a"))
            assertEquals(SyncResult.Done, engine.sync())
            computer.requests.clear()

            // An older computer has no token for them: what the copy holds stays, and nothing is asked.
            computer.suggestions = null
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(listOf("a"), copy.suggestions().map { it.id })
            assertEquals(emptyList(), computer.asked(listing))
        }

    @Test
    fun anItemThatIsNotASuggestionIsLeftOutAndTheRestStays() =
        runTest {
            computer.suggestions =
                listOf(
                    suggestionItem("a"),
                    // It has an id and a state, but it is not a suggestion: a newer kind of item.
                    buildJsonObject {
                        put("kind", "hologram")
                        put("id", "h")
                        put("state", "open")
                    },
                    buildJsonObject { put("kind", "suggestion") },
                    suggestionItem("b", run = buildJsonObject { put("status", "levitating") }),
                )

            assertEquals(SyncResult.Done, engine.sync())

            // The run it cannot read is left off the card; the card stays.
            assertEquals(listOf("a", "b"), copy.suggestions().map { it.id })
            assertNull(copy.suggestions().last().run)
        }

    @Test
    fun anItemInAStateThePhoneHasNoWordForIsLeftOutAndTheRestStays() =
        runTest {
            computer.suggestions =
                listOf(
                    suggestionItem("a"),
                    suggestionItem("snoozed-one", state = "snoozed"),
                    suggestionItem("b", state = "closed"),
                )

            assertEquals(SyncResult.Done, engine.sync())

            // The computer sends open and closed. A third word is not guessed into one of the three lists.
            assertEquals(listOf("a", "b"), copy.suggestions().map { it.id })
        }

    @Test
    fun aSuggestionThatWasCutDownToItsIdAndStateStillShows() =
        runTest {
            computer.suggestions = listOf(cutItem("big", "open"))

            assertEquals(SyncResult.Done, engine.sync())

            val card = copy.suggestions().single()
            assertEquals("big", card.id)
            assertTrue(card.cut)
            assertNull(card.run)
            assertEquals(SuggestionGroup.NEW, card.group)
        }

    @Test
    fun aClosedSuggestionThatWasCutDownShowsAsDone() =
        runTest {
            computer.suggestions = listOf(cutItem("big", "closed"))

            assertEquals(SyncResult.Done, engine.sync())

            // A cut card has no run, so the phone cannot know it is in progress: closed means Done.
            assertEquals(SuggestionGroup.DONE, copy.suggestions().single().group)
        }

    @Test
    fun pairingAnotherComputerEmptiesTheSuggestionsOfTheOldOne() =
        runTest {
            computer.suggestions = listOf(suggestionItem("a"))
            assertEquals(SyncResult.Done, engine.sync())

            copy.adoptComputer("another computer")

            assertEquals(emptyList(), copy.suggestions())
            assertNull(copy.syncRecord().suggestionsToken)
        }
}

/** The same suggestions from a computer that gives them as objects of a type. */
class SyncSuggestionsAsObjectsTest : SyncSuggestionsCases(FORMAT_TYPES)

/** The suggestions from a computer that lists them by their own command. */
class SyncSuggestionsTest : SyncSuggestionsCases(FORMAT_TYPES - 1)
