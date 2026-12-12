package cf.construct.mobile.core.database

import cf.construct.mobile.core.construct.SuggestionSample
import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.SuggestionAct
import cf.construct.mobile.core.model.WaitingAct
import kotlinx.coroutines.Dispatchers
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
        assertTrue(store.requestSuggestionAct("s-pricing", run, "t1"))
        assertEquals(listOf(WaitingAct("s-pricing", run)), store.suggestionActs())

        store.suggestionActTaken("s-pricing")
        assertEquals(emptyList(), store.suggestionActs())
    }

    @Test
    fun aRefusalIsKeptWithItsReasonAndANewPressClearsIt() {
        withSuggestions()
        store.requestSuggestionAct("s-pricing", run, "t1")
        store.suggestionActRefused("s-pricing", "no folder")
        assertEquals("no folder", store.suggestionActs().single().refused)

        store.requestSuggestionAct("s-pricing", SuggestionAct(ActKind.CLOSE), "t2")
        assertEquals(WaitingAct("s-pricing", SuggestionAct(ActKind.CLOSE)), store.suggestionActs().single())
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
}
