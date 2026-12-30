package cf.construct.mobile.feature.suggestions

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.construct.StepsReader
import cf.construct.mobile.core.construct.SuggestionSample
import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.RunStatus
import cf.construct.mobile.core.model.StepKind
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionAct
import cf.construct.mobile.core.model.SuggestionRun
import cf.construct.mobile.core.model.SuggestionStep
import cf.construct.mobile.core.model.SuggestionSteps
import cf.construct.mobile.core.model.WaitingAct
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.datetime.TimeZone
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Instant

/** The steps of a run are asked while its card is on screen and the run goes, and at no other time. */
@OptIn(ExperimentalCoroutinesApi::class)
class StepsHolderTest {
    private class Copy(
        base: Construct,
    ) : Construct by base {
        val list = MutableStateFlow<Outcome<List<Suggestion>>>(Outcome.Ok(SuggestionSample.all))
        val tells = MutableStateFlow(true)

        override val suggestions: Flow<Outcome<List<Suggestion>>> = list
        override val stepsTold: Flow<Boolean> = tells

        val acts = MutableStateFlow<List<WaitingAct>>(emptyList())

        override val waitingActs: Flow<Outcome<List<WaitingAct>>> = acts.map { Outcome.Ok(it) }
    }

    /** The computer: the steps of each run, and what was asked of it. Null is a computer out of reach. */
    private class Computer : StepsReader {
        val runs = mutableMapOf<String, SuggestionSteps?>()
        val asked = mutableListOf<Pair<String, Int>>()

        override suspend fun steps(
            id: String,
            after: Int,
        ): SuggestionSteps? {
            asked += id to after
            return runs[id]?.let { run -> run.copy(entries = run.entries.filter { it.number > after }) }
        }

        fun did(
            id: String,
            vararg texts: String,
            session: String = "one",
            running: Boolean = true,
        ) {
            val steps = texts.mapIndexed { at, text -> SuggestionStep(at + 1, StepKind.TOOL, text) }
            runs[id] = SuggestionSteps(running, session, steps.size, steps)
        }
    }

    private class Page(
        val scope: TestScope,
    ) {
        val copy = Copy(FakeConstruct(scope.backgroundScope))
        val computer = Computer()
        val cards =
            SuggestionsHolder(copy, scope.backgroundScope, { Instant.parse("2026-01-03T10:40:00Z") }, { TimeZone.UTC })
        val steps = StepsHolder(copy, computer, cards.state, scope.backgroundScope)
        var ended = 0

        init {
            steps.onNews = { ended++ }
            steps.setOnScreen(true)
        }

        fun open(id: String) {
            scope.runCurrent()
            cards.open(id)
            scope.runCurrent()
        }

        fun later(times: Int = 1) {
            scope.advanceTimeBy((STEPS_INTERVAL_MILLIS * times).milliseconds)
            scope.runCurrent()
        }

        val shown: StepsState
            get() {
                val card = cards.state.value.card
                return steps.state.value.of(card?.id.orEmpty())
            }
        val lines get() = shown.lines.map { it.text }
    }

    private val going = SuggestionSample.inProgress.id

    @Test
    fun anOpenCardShowsWhatItsRunDoesAsItGoes() =
        runTest {
            val page = Page(this)
            page.computer.did(going, "Reading a file")
            page.open(going)
            assertEquals(listOf("Reading a file"), page.lines)
            assertEquals("What it does shows below, step by step.", page.shown.hint)

            page.computer.did(going, "Reading a file", "Searching the web")
            assertEquals(1, page.lines.size)
            page.later()

            assertEquals(listOf("Reading a file", "Searching the web"), page.lines)
            assertEquals(listOf(going to 0, going to 1), page.computer.asked)
        }

    @Test
    fun aReplyOfThePersonIsWordedInTheList() =
        runTest {
            val page = Page(this)
            page.computer.runs[going] = SuggestionSteps(true, "one", 1, listOf(SuggestionStep(1, StepKind.REPLY)))
            page.open(going)

            assertEquals(listOf("You asked for changes"), page.lines)
        }

    @Test
    fun aRunWithNoStepYetIsStartingUp() =
        runTest {
            val page = Page(this)
            page.computer.did(going)
            page.open(going)

            assertTrue(page.shown.starting)
        }

    @Test
    fun aCardThatIsBeingAddedAsAnItemAsksForASyncUntilTheComputerHasDoneIt() =
        runTest {
            val page = Page(this)
            val id = SuggestionSample.newOne.id
            page.open(id)
            page.copy.acts.value = listOf(WaitingAct(id, SuggestionAct(ActKind.RUN, "do_it")))
            page.later(2)
            assertEquals(0, page.ended, "another press goes once")

            page.copy.acts.value = listOf(WaitingAct(id, SuggestionAct(ActKind.RUN, "add_item")))
            runCurrent()
            // The press itself starts the first sync.
            assertEquals(0, page.ended)
            page.later(2)
            assertEquals(2, page.ended)

            page.steps.setOnScreen(false)
            page.later(2)
            assertEquals(2, page.ended)
            page.steps.setOnScreen(true)
            page.later()
            assertEquals(3, page.ended)

            page.copy.acts.value = emptyList()
            page.later(2)
            assertEquals(3, page.ended)
            assertEquals(emptyList(), page.computer.asked)
        }

    @Test
    fun nothingIsAskedForACardWithNoRunGoing() =
        runTest {
            val page = Page(this)
            page.later(2)
            page.open(SuggestionSample.newOne.id)
            page.later(2)
            page.open(SuggestionSample.done.id)
            page.later(2)

            assertEquals(emptyList(), page.computer.asked)
        }

    @Test
    fun nothingIsAskedWhileTheCardIsNotOnScreen() =
        runTest {
            val page = Page(this)
            page.computer.did(going, "Reading a file")
            page.open(going)
            page.steps.setOnScreen(false)
            page.later(3)
            assertEquals(1, page.computer.asked.size)
            // What is known stays for when the person is back, and the asking goes on after it.
            assertEquals(listOf("Reading a file"), page.lines)

            page.steps.setOnScreen(true)
            runCurrent()
            assertEquals(listOf(going to 0, going to 1), page.computer.asked)
        }

    @Test
    fun theStepsGoWithTheCard() =
        runTest {
            val page = Page(this)
            page.computer.did(going, "Reading a file")
            page.open(going)
            page.cards.closeCard()
            page.later(3)
            assertEquals(1, page.computer.asked.size)
            assertEquals(StepsState(), page.steps.state.value)

            page.open(going)
            assertEquals(going to 0, page.computer.asked.last())
        }

    @Test
    fun anOlderComputerIsNotAsked() =
        runTest {
            val page = Page(this)
            page.copy.tells.value = false
            page.open(going)
            page.later(3)

            assertEquals(emptyList(), page.computer.asked)
            assertEquals("This page updates when the run ends.", page.shown.hint)
            assertFalse(page.shown.starting)
        }

    @Test
    fun aComputerOutOfReachIsAskedAgainAndWhatIsKnownStays() =
        runTest {
            val page = Page(this)
            page.computer.runs[going] = null
            page.open(going)
            assertFalse(page.shown.starting)
            assertEquals("This page updates when the run ends.", page.shown.hint)

            page.computer.did(going, "Reading a file")
            page.later()
            page.computer.runs[going] = null
            page.later()

            assertEquals(listOf("Reading a file"), page.lines)
        }

    @Test
    fun theEndOfTheRunAsksForASyncUntilTheCopyHasIt() =
        runTest {
            val page = Page(this)
            page.computer.did(going, "Reading a file")
            page.open(going)
            assertEquals(0, page.ended)

            page.computer.did(going, "Reading a file", "Writing a file", running = false)
            page.later()
            assertEquals(1, page.ended)
            assertEquals(listOf("Reading a file", "Writing a file"), page.lines)
            page.later()
            assertEquals(2, page.ended)

            val run = SuggestionRun(status = RunStatus.DONE, message = "It is in your drafts.")
            page.copy.list.value = Outcome.Ok(listOf(SuggestionSample.inProgress.copy(run = run)))
            page.later(3)

            assertEquals(2, page.ended)
            assertEquals(3, page.computer.asked.size)
            assertEquals(StepsState(), page.steps.state.value)
        }

    @Test
    fun anotherRunOfTheSameCardIsReadFromItsStart() =
        runTest {
            val page = Page(this)
            page.computer.did(going, "Reading a file", "Writing a file")
            page.open(going)

            page.computer.did(going, "Looking at the mail", "Reading a page", "Writing a note", session = "two")
            page.later()

            assertEquals(listOf("Looking at the mail", "Reading a page", "Writing a note"), page.lines)
        }

    @Test
    fun theStepsOfOneCardAreNotShownOnAnother() {
        val state = StepsState("a", told = true, lines = listOf(StepLine(1, StepKind.TOOL, "Reading a file")))

        assertEquals(state, state.of("a"))
        assertEquals(StepsState(), state.of("b"))
    }

    @Test
    fun aLongRunShowsItsLastStepsAndTheOthersWhenAsked() {
        val lines = List(7) { StepLine(it + 1, StepKind.TOOL, "step ${it + 1}") }
        val long = StepsState("a", told = true, lines = lines)
        val short = StepsState("a", told = true, lines = lines.take(5))

        assertEquals(listOf(3, 4, 5, 6, 7), long.shown(all = false).map { it.number })
        assertEquals("Show earlier steps (2 more)", long.moreText(all = false))
        assertEquals(lines, long.shown(all = true))
        assertEquals("Show less", long.moreText(all = true))
        assertEquals(5, short.shown(all = false).size)
        assertEquals("", short.moreText(all = false))
    }
}
