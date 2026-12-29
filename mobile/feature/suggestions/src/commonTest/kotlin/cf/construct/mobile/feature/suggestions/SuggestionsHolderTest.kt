package cf.construct.mobile.feature.suggestions

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.construct.SuggestionSample
import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.MAX_WORDS
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.RunStatus
import cf.construct.mobile.core.model.STATE_CLOSED
import cf.construct.mobile.core.model.STATE_OPEN
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionAct
import cf.construct.mobile.core.model.SuggestionChoice
import cf.construct.mobile.core.model.SuggestionGroup
import cf.construct.mobile.core.model.SuggestionRun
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

        val takesWords = MutableStateFlow(true)

        override val wordsTaken: Flow<Boolean> = takesWords

        val takesItems = MutableStateFlow(true)

        override val itemsTaken: Flow<Boolean> = takesItems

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
            assertEquals("Seen in Mail, 3 h ago", working.where)

            holder.showGroup(SuggestionGroup.DONE)
            runCurrent()
            val done =
                holder.state.value.rows
                    .single()
            assertEquals("s-review", done.id)
            assertEquals("18 h ago", done.where.substringAfter(", "))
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
            assertEquals(listOf("do_it", "create_task", "add_item"), card.options.map { it.id })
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

    private val finished = SuggestionSample.done.copy(state = STATE_OPEN)
    private val failed =
        SuggestionSample.newOne.copy(run = SuggestionRun(RunStatus.FAILED, "do_it", "Stopped", sessionBegan = true))
    private val nothingToRun = SuggestionSample.newOne.copy(choices = SuggestionSample.newOne.choices.takeLast(1))

    /** The card of [suggestion], opened in a holder over a copy that holds only it. */
    private fun TestScope.opened(
        suggestion: Suggestion,
        copy: Copy = copy(),
    ): SuggestionsHolder {
        copy.list.value = Outcome.Ok(listOf(suggestion))
        val holder = holder(copy)
        runCurrent()
        holder.open(suggestion.id)
        runCurrent()
        return holder
    }

    @Test
    fun aRunThatEndedTakesAReplyWithTheWordsOfTheComputersPage() =
        runTest {
            for (suggestion in listOf(finished, finished.copy(state = STATE_CLOSED))) {
                val words =
                    assertNotNull(
                        opened(suggestion)
                            .state.value.card
                            ?.words,
                    )
                assertEquals(ActKind.REPLY, words.kind)
                assertEquals("Tell Construct what to change", words.label)
                assertEquals("Say what should be different", words.placeholder)
                assertEquals(
                    "Construct carries on in the same session, with everything it did so far.",
                    words.hint,
                )
            }
            val again =
                assertNotNull(
                    opened(failed)
                        .state.value.card
                        ?.words,
                )
            assertEquals(ActKind.REPLY, again.kind)
            assertTrue(again.hint.startsWith("The run stopped before it was done."))
        }

    @Test
    fun aNewSuggestionWithNothingToRunTakesWords() =
        runTest {
            val addItem = SuggestionChoice("add_item", "Add as my item")
            for (choices in listOf(emptyList(), nothingToRun.choices, nothingToRun.choices + addItem)) {
                val card = assertNotNull(opened(nothingToRun.copy(choices = choices)).state.value.card)
                val words = assertNotNull(card.words)
                assertEquals(ActKind.INSTRUCT, words.kind)
                assertEquals("Tell Construct what to do", words.label)
                assertEquals("Say what to do about this", words.placeholder)
                assertTrue(words.hint.startsWith("Construct has no action for this one."))
            }
        }

    @Test
    fun aSuggestionIsAddedAsAnItemWhereTheComputerTakesThat() =
        runTest {
            val copy = copy()
            copy.takesItems.value = false
            val holder = opened(SuggestionSample.newOne, copy)

            fun labels() =
                holder.state.value.card
                    ?.options
                    ?.map { it.label }
            assertEquals(listOf("Do it", "Create task"), labels())
            copy.takesItems.value = true
            runCurrent()
            assertEquals(listOf("Do it", "Create task", "Add as my item"), labels())

            holder.run("add_item")
            runCurrent()
            val card = assertNotNull(holder.state.value.card)
            assertEquals("Add as my item", card.waitingFor)
            assertEquals("The computer adds it to your Memory. This can take up to a minute.", card.waitingNote)
            assertTrue(card.adding)

            copy.acts.value = copy.acts.value.map { it.copy(refused = "not kept") }
            runCurrent()
            val refused = assertNotNull(holder.state.value.card)
            assertEquals("Construct could not add it to your Memory. Try again.", refused.refused)
            assertFalse(refused.adding)
            assertFalse(refused.waiting)
        }

    @Test
    fun noFieldWhereTheComputerTakesNoWords() =
        runTest {
            val neverBegan = failed.copy(run = failed.run?.copy(sessionBegan = false))
            for (suggestion in listOf(
                SuggestionSample.newOne,
                SuggestionSample.inProgress,
                neverBegan,
                failed.copy(state = STATE_CLOSED),
                nothingToRun.copy(state = STATE_CLOSED),
            )) {
                assertNull(
                    opened(suggestion)
                        .state.value.card
                        ?.words,
                    suggestion.id,
                )
            }
            // A computer that is too old for it.
            val copy = copy()
            copy.takesWords.value = false
            val holder = opened(finished, copy)
            assertNull(
                holder.state.value.card
                    ?.words,
            )
            copy.takesWords.value = true
            runCurrent()
            assertNotNull(
                holder.state.value.card
                    ?.words,
            )
        }

    @Test
    fun theWordsWaitOnTheCardAndTheFieldIsEmptyAfterIt() =
        runTest {
            val copy = copy()
            val holder = opened(finished, copy)
            var asked = 0
            holder.onActed = { asked++ }
            holder.sendWords()
            holder.edit("  ")
            holder.sendWords()
            runCurrent()
            assertEquals(0, copy.pressed.size, "nothing to send")

            holder.edit(" Name the author \n")
            assertEquals(
                " Name the author \n",
                holder.state.value.card
                    ?.draft,
                "at once, for the cursor",
            )
            holder.sendWords()
            runCurrent()
            assertEquals(
                listOf(finished.id to SuggestionAct(ActKind.REPLY, words = "Name the author")),
                copy.pressed,
            )
            assertEquals(1, asked)
            val card = assertNotNull(holder.state.value.card)
            assertTrue(card.waiting)
            assertEquals("Your message", card.waitingFor)
            assertEquals("It goes at the next sync, and the computer does it then.", card.waitingNote)
            assertFalse(card.adding)
            assertEquals("Name the author", card.waitingWords)
            assertEquals("", card.draft)
        }

    @Test
    fun refusedWordsAreBackInTheFieldAndCanBeChanged() =
        runTest {
            val copy = copy()
            val holder = opened(finished, copy)
            val act = SuggestionAct(ActKind.REPLY, words = "Name the author")
            copy.acts.value = listOf(WaitingAct(finished.id, act, refused = "busy"))
            runCurrent()
            val card = assertNotNull(holder.state.value.card)
            assertEquals("Name the author", card.draft)
            assertEquals("", card.waitingWords)
            assertTrue(card.refused.startsWith("Construct is working on this one already."))
            holder.edit("")
            assertEquals(
                "",
                holder.state.value.card
                    ?.draft,
            )
            runCurrent()
            assertEquals(
                "",
                holder.state.value.card
                    ?.draft,
            )
        }

    @Test
    fun aDraftStaysWithItsSuggestionWhileTheCopyChangesAndTheCardIsClosed() =
        runTest {
            val copy = copy()
            val holder = opened(finished, copy)
            holder.edit("Name the")
            copy.list.value = Outcome.Ok(listOf(SuggestionSample.newOne, finished))
            runCurrent()
            assertEquals(
                "Name the",
                holder.state.value.card
                    ?.draft,
            )
            holder.closeCard()
            holder.open(SuggestionSample.newOne.id)
            runCurrent()
            assertEquals(
                "",
                holder.state.value.card
                    ?.draft,
            )
            holder.open(finished.id)
            runCurrent()
            assertEquals(
                "Name the",
                holder.state.value.card
                    ?.draft,
            )
        }

    @Test
    fun moreWordsThanTheComputerTakesAreNotSent() =
        runTest {
            val copy = copy()
            val holder = opened(finished, copy)
            holder.edit("x".repeat(MAX_WORDS))
            assertTrue(
                holder.state.value.card!!
                    .canSend,
            )
            holder.edit("x".repeat(MAX_WORDS + 1))
            val card = holder.state.value.card!!
            assertFalse(card.canSend)
            assertTrue(card.tooLong)
            assertEquals("Construct takes 4000 characters at most. This has 4001.", card.tooLongText)
            holder.sendWords()
            runCurrent()
            assertEquals(0, copy.pressed.size)
        }

    @Test
    fun aReplyThatFailedOnTheComputerSaysWhyUnderTheMessageItLeft() =
        runTest {
            val run = finished.run!!.copy(replyFailed = "The agent lost the session")
            val card = assertNotNull(opened(finished.copy(run = run)).state.value.card)
            assertEquals("Created ATL-14 in your tracker.", card.answer)
            assertEquals("Your last message did not go through: The agent lost the session", card.problem)
        }
}
