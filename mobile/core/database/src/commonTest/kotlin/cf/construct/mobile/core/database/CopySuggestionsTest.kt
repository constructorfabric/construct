package cf.construct.mobile.core.database

import cf.construct.mobile.core.construct.SuggestionSample
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.Suggestion
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The computer's suggestions as the copy keeps them and gives them to the page. */
@OptIn(ExperimentalCoroutinesApi::class)
class CopySuggestionsTest {
    private val store = CopyStore(newInMemoryDriver())
    private val construct = DatabaseConstruct(store, Dispatchers.Unconfined)

    private fun update(
        token: String,
        suggestions: List<Suggestion>,
    ) = CopyUpdate("A", "2026-12-08T10:00:00Z", null, suggestions = SuggestionsUpdate(token, suggestions))

    @Test
    fun aCopyThatNeverSyncedHoldsNoSuggestionsAndNoToken() {
        assertEquals(emptyList(), store.suggestions())
        assertNull(store.syncRecord().suggestionsToken)
    }

    @Test
    fun aSyncReplacesTheListWholeInTheOrderTheComputerGaveItAndKeepsItsToken() {
        store.adoptComputer("A")
        store.applySync(update("s1", SuggestionSample.all))
        assertEquals(SuggestionSample.all, store.suggestions())
        assertEquals("s1", store.syncRecord().suggestionsToken)

        store.applySync(update("s2", listOf(SuggestionSample.done, SuggestionSample.newOne)))

        assertEquals(listOf("s-review", "s-pricing"), store.suggestions().map { it.id })
        assertEquals("s2", store.syncRecord().suggestionsToken)
    }

    @Test
    fun aSyncWithNoSuggestionsPartLeavesTheListAndTheTokenAsTheyWere() {
        store.adoptComputer("A")
        store.applySync(update("s1", SuggestionSample.all))

        store.applySync(CopyUpdate("A", "2026-12-08T11:00:00Z", null))

        assertEquals(SuggestionSample.all, store.suggestions())
        assertEquals("s1", store.syncRecord().suggestionsToken)
    }

    @Test
    fun aComputerWithNoSuggestionsEmptiesTheList() {
        store.adoptComputer("A")
        store.applySync(update("s1", SuggestionSample.all))

        store.applySync(update("s2", emptyList()))

        assertEquals(emptyList(), store.suggestions())
        assertEquals("s2", store.syncRecord().suggestionsToken)
    }

    @Test
    fun anotherComputerAndAnEraseTakeTheSuggestionsAndTheirToken() {
        store.adoptComputer("A")
        store.applySync(update("s1", SuggestionSample.all))

        store.adoptComputer("B")
        assertEquals(emptyList(), store.suggestions())
        assertNull(store.syncRecord().suggestionsToken)

        store.adoptComputer("A")
        store.applySync(update("s1", SuggestionSample.all))
        store.deleteEverything()
        assertEquals(emptyList(), store.suggestions())
    }

    @Test
    fun theSamplesFillAnEmptyCopyWithOneSuggestionOfEachList() {
        assertTrue(store.seedWithSampleData())

        assertEquals(SuggestionSample.all, store.suggestions())
    }

    @Test
    fun thePageGetsTheListNowAndAgainOnlyWhenItChanges() =
        runTest(UnconfinedTestDispatcher()) {
            store.adoptComputer("A")
            val seen = mutableListOf<Outcome<List<Suggestion>>>()
            val job = launch(UnconfinedTestDispatcher(testScheduler)) { construct.suggestions.collect { seen += it } }
            runCurrent()
            assertEquals(listOf<Outcome<List<Suggestion>>>(Outcome.Ok(emptyList())), seen)

            store.applySync(update("s1", SuggestionSample.all))
            runCurrent()
            assertEquals(Outcome.Ok(SuggestionSample.all), seen.last())
            val after = seen.size

            // The computer's token moved but the list did not: the page hears nothing.
            store.applySync(update("s2", SuggestionSample.all))
            runCurrent()
            assertEquals(after, seen.size)
            job.cancel()
        }
}
