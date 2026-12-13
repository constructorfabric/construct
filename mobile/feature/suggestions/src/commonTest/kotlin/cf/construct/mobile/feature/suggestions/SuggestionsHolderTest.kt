package cf.construct.mobile.feature.suggestions

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.construct.SuggestionSample
import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.STATE_CLOSED
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionAct
import cf.construct.mobile.core.model.SuggestionGroup
import cf.construct.mobile.core.model.WaitingAct
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.datetime.TimeZone
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Instant

@OptIn(ExperimentalCoroutinesApi::class)
class SuggestionsHolderTest {
    /** The copy as the holder sees it: the list of suggestions, which the test changes as a sync would. */
    private class Copy(
        base: Construct,
    ) : Construct by base {
        val list = MutableStateFlow<Outcome<List<Suggestion>>>(Outcome.Ok(SuggestionSample.all))

        override val suggestions: Flow<Outcome<List<Suggestion>>> = list

        val acts = MutableStateFlow<List<WaitingAct>>(emptyList())
        val pressed = mutableListOf<Pair<String, SuggestionAct>>()

        override val waitingActs: Flow<Outcome<List<WaitingAct>>> = acts.map { Outcome.Ok(it) }

        override suspend fun actOnSuggestion(
            id: String,
            act: SuggestionAct,
        ): Outcome<Unit> {
            pressed += id to act
            acts.value = acts.value.filter { it.suggestionId != id } + WaitingAct(id, act)
            return Outcome.Ok(Unit)
        }
    }

    private var now = Instant.parse("2026-01-03T10:40:00Z")

    private fun TestScope.copy() = Copy(FakeConstruct(backgroundScope))

    private fun TestScope.holder(copy: Copy) = SuggestionsHolder(copy, backgroundScope, { now }, { TimeZone.UTC })

    @Test
    fun showsTheThreeListsWithTheirCountsAndTheNewOneFirst() =
        runTest {
            val holder = holder(copy())
            runCurrent()

            val state = holder.state.value
            assertTrue(state.read)
            assertFalse(state.loading)
            assertEquals(SuggestionGroup.NEW, state.group)
            assertEquals(listOf(1, 1, 1), listOf(state.newCount, state.inProgressCount, state.doneCount))
            assertEquals(3, state.total)
            val row = state.rows.single()
            assertEquals("s-pricing", row.id)
            assertEquals("Send the updated pricing deck", row.title)
            assertEquals("Seen in Slack, 2 h ago", row.where)
            assertEquals(RowNote.NONE, row.note)
        }

    @Test
    fun anotherListShowsItsOwnRowsAndAClosedCardGoesBack() =
        runTest {
            val holder = holder(copy())
            runCurrent()

            holder.showGroup(SuggestionGroup.IN_PROGRESS)
            runCurrent()
            val working =
                holder.state.value.rows
                    .single()
            assertEquals("s-invoice", working.id)
            assertEquals(RowNote.WORKING, working.note)
            assertEquals("Reading the invoice thread", working.latest)
            assertEquals("Seen in Mail, 3 h ago", working.where)

            holder.showGroup(SuggestionGroup.DONE)
            runCurrent()
            val done =
                holder.state.value.rows
                    .single()
            assertEquals("s-review", done.id)
            assertEquals("18 h ago", done.where.substringAfter(", "))
            assertEquals("", done.latest)
        }

    @Test
    fun opensTheCardOfASuggestionWordedAsTheComputerPageWordsIt() =
        runTest {
            val holder = holder(copy())
            runCurrent()

            holder.open("s-pricing")
            runCurrent()

            val card = assertNotNull(holder.state.value.card)
            assertEquals("From Maria Ivanova", card.byline)
            assertEquals("Send the updated pricing deck", card.title)
            assertEquals("Seen in Slack, 2 h ago", card.where)
            assertEquals(SuggestionSample.newOne.quote, card.quote)
            assertEquals(listOf(SuggestionKnown("Project", "Atlas")), card.known)
            assertEquals(listOf("do_it", "create_task"), card.options.map { it.id })
            assertEquals("Do it", card.options.first().label)
            assertEquals("", card.answer)

            holder.closeCard()
            runCurrent()
            assertNull(holder.state.value.card)
            assertEquals(1, holder.state.value.rows.size)
        }

    @Test
    fun theCardOfADoneSuggestionHasTheAnswerAndTheTask() =
        runTest {
            val holder = holder(copy())
            runCurrent()

            holder.open("s-review")
            runCurrent()

            val card = assertNotNull(holder.state.value.card)
            assertEquals(SuggestionGroup.DONE, card.group)
            assertEquals("Created ATL-14 in your tracker.", card.answer)
            assertEquals(listOf(SuggestionKnown("Task", "ATL-14")), card.known)
            assertTrue(card.options.isEmpty())
        }

    @Test
    fun theCardOfARunningSuggestionSaysWhatItIsDoing() =
        runTest {
            val holder = holder(copy())
            runCurrent()

            holder.open("s-invoice")
            runCurrent()

            val card = assertNotNull(holder.state.value.card)
            assertEquals("Your idea", card.byline)
            assertEquals(RowNote.WORKING, card.note)
            assertEquals("Reading the invoice thread", card.working)
            assertTrue(card.options.isEmpty())
        }

    @Test
    fun aSuggestionThatTheComputerClosesMovesToDoneWhileItsCardStaysOpen() =
        runTest {
            val copy = copy()
            val holder = holder(copy)
            runCurrent()
            holder.open("s-pricing")
            runCurrent()

            val closed = SuggestionSample.newOne.copy(state = STATE_CLOSED)
            copy.list.value = Outcome.Ok(listOf(closed, SuggestionSample.inProgress, SuggestionSample.done))
            runCurrent()

            val state = holder.state.value
            assertEquals(listOf(0, 1, 2), listOf(state.newCount, state.inProgressCount, state.doneCount))
            assertEquals(SuggestionGroup.DONE, assertNotNull(state.card).group)
        }

    @Test
    fun aCardClosesWhenItsSuggestionLeavesAndDoesNotComeBackWithIt() =
        runTest {
            val copy = copy()
            val holder = holder(copy)
            runCurrent()
            holder.open("s-pricing")
            runCurrent()

            copy.list.value = Outcome.Ok(listOf(SuggestionSample.inProgress, SuggestionSample.done))
            runCurrent()
            assertNull(holder.state.value.card)
            assertEquals(0, holder.state.value.newCount)

            copy.list.value = Outcome.Ok(SuggestionSample.all)
            runCurrent()
            assertNull(holder.state.value.card)
            assertEquals(1, holder.state.value.newCount)
        }

    @Test
    fun aSuggestionTheCopyDoesNotHoldIsNotOpened() =
        runTest {
            val holder = holder(copy())
            runCurrent()

            holder.open("nobody")
            runCurrent()

            assertNull(holder.state.value.card)
        }

    @Test
    fun anEmptyCopyIsReadAndShowsNothing() =
        runTest {
            val copy = copy()
            copy.list.value = Outcome.Ok(emptyList())
            val holder = holder(copy)
            runCurrent()

            val state = holder.state.value
            assertTrue(state.read)
            assertEquals(0, state.total)
            assertTrue(state.rows.isEmpty())
        }

    @Test
    fun aFailedReadKeepsWhatIsOnScreenAndSaysWhy() =
        runTest {
            val copy = copy()
            val holder = holder(copy)
            runCurrent()

            copy.list.value = Outcome.Failed("the copy could not be read")
            runCurrent()

            val state = holder.state.value
            assertEquals("the copy could not be read", state.failure)
            assertFalse(state.loading)
            assertEquals("s-pricing", state.rows.single().id)

            copy.list.value = Outcome.Ok(SuggestionSample.all)
            runCurrent()
            assertNull(holder.state.value.failure)
        }

    @Test
    fun afterAFailedReadTheListsStillAnswerTheChoicesOfThePerson() =
        runTest {
            val copy = copy()
            val holder = holder(copy)
            runCurrent()
            copy.list.value = Outcome.Failed("the copy could not be read")
            runCurrent()

            holder.showGroup(SuggestionGroup.IN_PROGRESS)
            runCurrent()
            assertEquals("the copy could not be read", holder.state.value.failure)
            assertEquals(SuggestionGroup.IN_PROGRESS, holder.state.value.group)
            val working = holder.state.value.rows
            assertEquals("s-invoice", working.single().id)

            holder.open("s-invoice")
            runCurrent()
            assertEquals("the copy could not be read", holder.state.value.failure)
            assertEquals("s-invoice", assertNotNull(holder.state.value.card).id)

            holder.closeCard()
            runCurrent()
            assertNull(holder.state.value.card)
            assertEquals("the copy could not be read", holder.state.value.failure)
        }

    @Test
    fun aCardThatIsOpenWhenAReadFailsStaysOpenBesideTheReason() =
        runTest {
            val copy = copy()
            val holder = holder(copy)
            runCurrent()
            holder.open("s-pricing")
            runCurrent()

            copy.list.value = Outcome.Failed("the copy could not be read")
            runCurrent()

            val state = holder.state.value
            assertEquals("the copy could not be read", state.failure)
            assertEquals("s-pricing", assertNotNull(state.card).id)
            assertEquals(listOf(1, 1, 1), listOf(state.newCount, state.inProgressCount, state.doneCount))
        }

    @Test
    fun aFirstReadThatFailsShowsItsReasonAndNothingElseUntilTheNextReadWorks() =
        runTest {
            val copy = copy()
            copy.list.value = Outcome.Failed("the copy could not be read")
            val holder = holder(copy)
            runCurrent()

            val failed = holder.state.value
            assertEquals("the copy could not be read", failed.failure)
            assertFalse(failed.loading)
            assertFalse(failed.read)
            assertEquals(0, failed.total)
            assertTrue(failed.rows.isEmpty())

            // A card cannot be opened on a copy that was never read.
            holder.open("s-pricing")
            runCurrent()
            assertNull(holder.state.value.card)

            copy.list.value = Outcome.Ok(SuggestionSample.all)
            runCurrent()
            val read = holder.state.value
            assertNull(read.failure)
            assertTrue(read.read)
            assertEquals(3, read.total)
        }

    @Test
    fun refreshAfterAFailureClearsItAndWordsTheTimesAgainForTheClockNow() =
        runTest {
            val copy = copy()
            val holder = holder(copy)
            runCurrent()
            copy.list.value = Outcome.Failed("the copy could not be read")
            runCurrent()
            val before = holder.state.value.rows
            assertEquals("Seen in Slack, 2 h ago", before.single().where)

            now = Instant.parse("2026-01-03T12:40:00Z")
            holder.refresh()
            // The reason goes at once, while the copy is read again, and what was on screen stays.
            assertNull(holder.state.value.failure)
            assertTrue(holder.state.value.loading)
            assertEquals(1, holder.state.value.rows.size)

            copy.list.value = Outcome.Ok(SuggestionSample.all)
            runCurrent()

            val state = holder.state.value
            assertNull(state.failure)
            assertEquals("Seen in Slack, 4 h ago", state.rows.single().where)
        }

    @Test
    fun refreshReadsAgainAndKeepsWhatIsOnScreenWhileItRuns() =
        runTest {
            val holder = holder(copy())
            runCurrent()

            holder.refresh()
            assertTrue(holder.state.value.loading)
            assertEquals(1, holder.state.value.rows.size)
            runCurrent()

            assertFalse(holder.state.value.loading)
            assertEquals(1, holder.state.value.rows.size)
        }

    @Test
    fun aPressWaitsOnTheCardAsksForASyncAndIsNotMadeTwice() =
        runTest {
            val copy = copy()
            val holder = holder(copy)
            var asked = 0
            holder.onActed = { asked++ }
            runCurrent()
            holder.open("s-pricing")
            runCurrent()
            assertTrue(
                holder.state.value.card!!
                    .canSettle,
            )

            holder.run("do_it")
            runCurrent()
            holder.run("do_it")
            holder.close()
            runCurrent()

            assertEquals(listOf("s-pricing" to SuggestionAct(ActKind.RUN, "do_it")), copy.pressed)
            assertEquals(1, asked)
            assertTrue(
                holder.state.value.card!!
                    .waiting,
            )
        }

    @Test
    fun aRefusalShowsOnTheCardAndAPressAgainIsAllowed() =
        runTest {
            val copy = copy()
            val holder = holder(copy)
            runCurrent()
            holder.open("s-pricing")
            copy.acts.value = listOf(WaitingAct("s-pricing", SuggestionAct(ActKind.CLOSE), refused = "no folder"))
            runCurrent()

            val card = holder.state.value.card!!
            assertFalse(card.waiting)
            assertTrue(card.refused.isNotEmpty())

            holder.dismiss()
            runCurrent()
            assertEquals(1, copy.pressed.size)
        }
}
