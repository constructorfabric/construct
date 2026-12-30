package cf.construct.mobile.core.database

import cf.construct.mobile.core.construct.SuggestionSample
import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.SuggestionAct
import cf.construct.mobile.core.model.WaitingAct
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** What the person pressed on a suggestion and the computer has not taken yet. */
class CopySuggestionActsTest {
    private val store = CopyStore(newInMemoryDriver())
    private val construct = DatabaseConstruct(store, Dispatchers.Unconfined)
    private val run = SuggestionAct(ActKind.RUN, "do_it")

    private fun withSuggestions() {
        store.adoptComputer("A")
        store.applySync(
            CopyUpdate(
                "A",
                "2026-12-08T10:00:00Z",
                null,
                suggestions = SuggestionsUpdate("s1", SuggestionSample.all),
            ),
        )
    }

    @Test
    fun aPressIsKeptUntilTheComputerTakesIt() {
        withSuggestions()
        assertTrue(store.requestSuggestionAct("s-pricing", run, "t1", "p1"))
        assertEquals(listOf(WaitingAct("s-pricing", run, press = "p1")), store.suggestionActs())

        store.suggestionActTaken("s-pricing")
        assertEquals(emptyList(), store.suggestionActs())
    }

    @Test
    fun aRefusalIsKeptWithItsReasonAndANewPressClearsIt() {
        withSuggestions()
        store.requestSuggestionAct("s-pricing", run, "t1")
        store.suggestionActRefused("s-pricing", "no folder")
        assertEquals("no folder", store.suggestionActs().single().refused)

        store.requestSuggestionAct("s-pricing", SuggestionAct(ActKind.CLOSE), "t2", "p2")
        assertEquals(
            WaitingAct("s-pricing", SuggestionAct(ActKind.CLOSE), press = "p2"),
            store.suggestionActs().single(),
        )
    }

    @Test
    fun aPressOnASuggestionTheCopyDoesNotHoldIsNotKept() {
        withSuggestions()
        assertFalse(store.requestSuggestionAct("nobody", run, "t1"))
        assertEquals(emptyList(), store.suggestionActs())
    }

    @Test
    fun aSyncThatDropsTheSuggestionDropsItsPressAndErasingDropsAll() {
        withSuggestions()
        store.requestSuggestionAct("s-pricing", run, "t1")
        store.requestSuggestionAct("s-review", SuggestionAct(ActKind.DISMISS), "t2")
        store.applySync(
            CopyUpdate(
                "A",
                "2026-12-08T10:05:00Z",
                null,
                suggestions = SuggestionsUpdate("s2", listOf(SuggestionSample.newOne)),
            ),
        )
        assertEquals(listOf("s-pricing"), store.suggestionActs().map { it.suggestionId })

        store.deleteEverything()
        assertEquals(emptyList(), store.suggestionActs())
    }

    @Test
    fun theConstructAcceptsAPressAndFailsForAnUnknownSuggestion() =
        runTest {
            withSuggestions()
            assertEquals(Outcome.Ok(Unit), construct.actOnSuggestion("s-pricing", run))
            assertEquals(
                Outcome.Failed(DatabaseConstruct.NO_SUCH_SUGGESTION),
                construct.actOnSuggestion("nobody", run),
            )
        }

    @Test
    fun theWordsAreKeptWithThePressAlsoAfterARefusalAndEachPressHasItsOwnId() {
        withSuggestions()
        val reply = SuggestionAct(ActKind.REPLY, words = "Name the author")
        store.requestSuggestionAct("s-review", reply, "t1")
        val first = store.suggestionActs().single()
        assertEquals(reply, first.act)
        store.suggestionActRefused("s-review", "busy")
        assertEquals(first.copy(refused = "busy"), store.suggestionActs().single())

        store.requestSuggestionAct("s-review", reply, "t2")
        val second = store.suggestionActs().single()
        assertEquals(null, second.refused)
        assertTrue(first.press.isNotEmpty() && second.press.isNotEmpty() && first.press != second.press)
    }

    @Test
    fun wordsAreTakenOnceTheComputerSaysSoAtASync() =
        runTest {
            withSuggestions()
            assertEquals(false, construct.wordsTaken.first())
            store.applySync(CopyUpdate("A", "2026-12-08T10:05:00Z", null, format = FORMAT_WORDS))
            assertEquals(true, construct.wordsTaken.first())
            store.applySync(CopyUpdate("A", "2026-12-08T10:06:00Z", null, format = FORMAT_WORDS - 1))
            assertEquals(false, construct.wordsTaken.first())
        }

    @Test
    fun itemsAreAddedOnceTheComputerSaysSoAtASync() =
        runTest {
            withSuggestions()
            assertEquals(false, construct.itemsTaken.first())
            store.applySync(CopyUpdate("A", "2026-12-08T10:05:00Z", null, format = FORMAT_ITEMS))
            assertEquals(true, construct.itemsTaken.first())
            store.applySync(CopyUpdate("A", "2026-12-08T10:06:00Z", null, format = FORMAT_ITEMS - 1))
            assertEquals(false, construct.itemsTaken.first())
        }

    @Test
    fun theStepsOfARunAreToldOnceTheComputerSaysSoAtASync() =
        runTest {
            withSuggestions()
            assertEquals(false, construct.stepsTold.first())
            store.applySync(CopyUpdate("A", "2026-12-08T10:05:00Z", null, format = FORMAT_STEPS))
            assertEquals(true, construct.stepsTold.first())
            store.applySync(CopyUpdate("A", "2026-12-08T10:06:00Z", null, format = FORMAT_STEPS - 1))
            assertEquals(false, construct.stepsTold.first())
        }
}
