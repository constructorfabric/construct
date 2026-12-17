package cf.construct.mobile.android

import android.graphics.Bitmap
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasProgressBarRangeInfo
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.test.platform.app.InstrumentationRegistry
import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.construct.NoSuggestionActs
import cf.construct.mobile.core.construct.Settle
import cf.construct.mobile.core.construct.SuggestionActs
import cf.construct.mobile.core.construct.SuggestionSample
import cf.construct.mobile.core.designsystem.DesignTopBar
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.STATE_OPEN
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionChoice
import cf.construct.mobile.feature.chat.ChatHistoryButton
import cf.construct.mobile.feature.suggestions.CUT_NOTE
import cf.construct.mobile.feature.suggestions.NO_SUGGESTIONS_TEXT
import cf.construct.mobile.feature.suggestions.NO_SUGGESTIONS_TITLE
import cf.construct.mobile.feature.suggestions.SuggestionsButton
import cf.construct.mobile.feature.suggestions.SuggestionsHolder
import cf.construct.mobile.feature.suggestions.SuggestionsScreen
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.onStart
import kotlinx.datetime.TimeZone
import org.junit.After
import org.junit.Rule
import java.io.File
import java.util.concurrent.atomic.AtomicInteger
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlin.time.Instant

/**
 * The Suggestions page on the emulator over the example suggestions of the fake: the three lists and the card of one
 * in each, what the page says when there is nothing to show, when the copy cannot be read and while it is not read yet,
 * the lightbulb in the bar with its number, and the Back arrow from a card to the list and on to the chat. The real
 * state holder runs behind the real screen, with a fixed clock so the words are the same on every run. A run that
 * passes `suggestionsTheme` also saves a picture of each state for the pull request.
 */
class SuggestionsPageTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val theme = InstrumentationRegistry.getArguments().getString("suggestionsTheme")

    /** The phone's copy as the page sees it: what it holds is set by the test, and each read of it is counted. */
    private class Copy(
        base: Construct,
        private val list: MutableStateFlow<Outcome<List<Suggestion>>>,
        private val reads: AtomicInteger,
        never: Boolean,
    ) : Construct by base {
        override val suggestions: Flow<Outcome<List<Suggestion>>> =
            (if (never) flow { awaitCancellation() } else list).onStart { reads.incrementAndGet() }

        fun hold(read: Outcome<List<Suggestion>>) {
            list.value = read
        }
    }

    /** What the buttons ask the computer: each call is noted, and it answers with [outcome] once [gate] opens. */
    private class Acts(
        offered: Boolean = true,
    ) : SuggestionActs {
        override val available: Flow<Boolean> = MutableStateFlow(offered)
        val calls = java.util.Collections.synchronizedList(mutableListOf<String>())

        @Volatile
        var outcome: Outcome<Unit> = Outcome.Ok(Unit)

        @Volatile
        var gate: CompletableDeferred<Unit>? = null

        override suspend fun settle(
            id: String,
            how: Settle,
        ): Outcome<Unit> = call("settle $id $how")

        override suspend fun run(
            id: String,
            option: String,
        ): Outcome<Unit> = call("run $id $option")

        private suspend fun call(text: String): Outcome<Unit> {
            calls += text
            gate?.await()
            return outcome
        }
    }

    private val reads = AtomicInteger()

    /** A copy that holds [first] (the example suggestions when none); with [never] it is never read at all. */
    private fun copy(
        first: Outcome<List<Suggestion>> = Outcome.Ok(SuggestionSample.all),
        never: Boolean = false,
    ) = Copy(FakeConstruct(scope), MutableStateFlow(first), reads, never)

    private fun holderOf(
        copy: Copy,
        acts: SuggestionActs = NoSuggestionActs,
    ): SuggestionsHolder {
        lateinit var holder: SuggestionsHolder
        compose.runOnUiThread {
            holder = SuggestionsHolder(copy, scope, { Instant.parse(NOW) }, { TimeZone.UTC }, acts)
        }
        return holder
    }

    private fun show(
        copy: Copy = copy(),
        acts: SuggestionActs = NoSuggestionActs,
    ) {
        val holder = holderOf(copy, acts)
        compose.setContent {
            ConstructTheme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    val state by holder.state.collectAsState()
                    SuggestionsScreen(
                        state,
                        onRefresh = holder::refresh,
                        onGroup = holder::showGroup,
                        onOpen = holder::open,
                        onChoose = holder::choose,
                        onClose = holder::close,
                    )
                }
            }
        }
    }

    private fun waitForText(text: String) =
        compose.waitUntil(WAIT_MS) { compose.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty() }

    private fun waitForNoText(text: String) =
        compose.waitUntil(WAIT_MS) { compose.onAllNodesWithText(text).fetchSemanticsNodes().isEmpty() }

    private fun shot(name: String) {
        if (theme == null) return
        compose.waitForIdle()
        val folder =
            File(
                checkNotNull(InstrumentationRegistry.getInstrumentation().targetContext.getExternalFilesDir(null)),
                "suggestions-shots",
            ).apply { mkdirs() }
        val bitmap = capture().asAndroidBitmap()
        File(folder, "$theme-$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    /** A slow emulator can miss the capture's deadline or get no frame; the picture is taken again a few times. */
    private fun capture(): ImageBitmap {
        var last: Throwable? = null
        repeat(CAPTURE_TRIES) {
            val taken = runCatching { compose.onRoot().captureToImage() }
            taken.getOrNull()?.let { return it }
            last = taken.exceptionOrNull()
            Thread.sleep(CAPTURE_PAUSE_MS)
        }
        throw checkNotNull(last)
    }

    /** The chip of a list by its whole label: "New" is not found in "Nothing new" or in the title of a row. */
    private fun chip(label: String) = compose.onNode(hasText(label) and hasClickAction())

    /**
     * Presses Back as the system does: the activity's dispatcher is asked, and what the page registered with it
     * answers. Going through the dispatcher keeps the test from depending on which window has the focus.
     */
    private fun pressBack() {
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
    }

    @After
    fun stop() = scope.cancel()

    @Test
    fun theThreeListsEachShowTheirSuggestionAndACardOpensFromARow() {
        show()
        waitForText("Send the updated pricing deck")
        compose.onNodeWithText("Seen in Slack, 2 h ago").assertExists()
        shot("suggestions-new")

        chip("In progress").performClick()
        waitForText("Reply to the invoice question from Finance")
        compose.onNodeWithText("Reading the invoice thread", substring = true).assertExists()
        shot("suggestions-in-progress")

        chip("Done").performClick()
        waitForText("Review the release notes")
        shot("suggestions-done")

        compose.onNode(hasText("Review the release notes") and hasClickAction()).performClick()
        waitForText("Construct’s final message")
        shot("card-done")
    }

    @Test
    fun theCardOfANewSuggestionListsWhatConstructCanDo() {
        show()
        waitForText("Send the updated pricing deck")
        compose.onNode(hasText("Send the updated pricing deck") and hasClickAction()).performClick()
        waitForText("What Construct can do")
        compose.onNodeWithText("From Maria Ivanova").assertExists()
        shot("card-new")
    }

    @Test
    fun theCardOfASuggestionInProgressSaysConstructIsWorkingOnIt() {
        show()
        waitForText("Send the updated pricing deck")
        chip("In progress").performClick()
        waitForText("Reply to the invoice question from Finance")
        compose.onNode(hasText("Reply to the invoice question from Finance") and hasClickAction()).performClick()
        waitForText("Construct is working on it.")
        shot("card-in-progress")
    }

    @Test
    fun theCardOfASuggestionTheComputerShortenedSaysSo() {
        show(copy(Outcome.Ok(listOf(SuggestionSample.newOne.copy(cut = true)))))
        waitForText("Send the updated pricing deck")
        compose.onNode(hasText("Send the updated pricing deck") and hasClickAction()).performClick()
        waitForText(CUT_NOTE)
        shot("card-cut")
    }

    @Test
    fun whenTheCopyHoldsNothingThePageSaysSoAndWhenOneListIsEmptyItSaysWhichOne() {
        val copy = copy(Outcome.Ok(emptyList()))
        show(copy)
        waitForText(NO_SUGGESTIONS_TITLE)
        compose.onNodeWithText(NO_SUGGESTIONS_TEXT).assertExists()
        shot("empty-all")

        // One suggestion that is new: the other two lists are empty, and each says it.
        copy.hold(Outcome.Ok(listOf(SuggestionSample.newOne)))
        waitForText("Send the updated pricing deck")
        compose.onAllNodesWithText(NO_SUGGESTIONS_TITLE).assertCountEquals(0)
        chip("In progress").performClick()
        waitForText("Nothing in progress")
        shot("empty-in-progress")
        chip("Done").performClick()
        waitForText("Nothing done yet")
        shot("empty-done")

        // Nothing is new while the person has one in progress and one done.
        copy.hold(Outcome.Ok(listOf(SuggestionSample.inProgress, SuggestionSample.done)))
        chip("New").performClick()
        waitForText("Nothing new")
        shot("empty-new")
    }

    @Test
    fun whileTheCopyIsNotReadYetThePageShowsAWaitingCircleAndNotAnEmptyPage() {
        show(copy(never = true))
        compose.waitUntil(WAIT_MS) {
            compose
                .onAllNodes(hasProgressBarRangeInfo(ProgressBarRangeInfo.Indeterminate))
                .fetchSemanticsNodes()
                .isNotEmpty()
        }
        compose.onAllNodesWithText(NO_SUGGESTIONS_TITLE).assertCountEquals(0)
        compose.onAllNodesWithText("Try again").assertCountEquals(0)
        shot("loading")
    }

    @Test
    fun aFirstReadThatFailsShowsItsReasonWithTryAgainWhichReadsAgain() {
        val copy = copy(Outcome.Failed(REASON))
        show(copy)
        waitForText(REASON)
        compose.onAllNodesWithText(NO_SUGGESTIONS_TITLE).assertCountEquals(0)
        shot("failed-first")

        val before = reads.get()
        compose.onNodeWithText("Try again").performClick()
        compose.waitUntil(WAIT_MS) { reads.get() > before }
        // Still failing, so the reason stays; when the copy can be read the lists come and the reason goes.
        waitForText(REASON)
        copy.hold(Outcome.Ok(SuggestionSample.all))
        waitForText("Send the updated pricing deck")
        waitForNoText(REASON)
        compose.onAllNodesWithText("Try again").assertCountEquals(0)
    }

    @Test
    fun aFailedReadKeepsTheListsOnScreenBesideTheReasonAndTheyStillAnswer() {
        val copy = copy()
        show(copy)
        waitForText("Send the updated pricing deck")
        copy.hold(Outcome.Failed(REASON))
        waitForText(REASON)
        compose.onNodeWithText("Send the updated pricing deck").assertExists()
        compose.onNodeWithText("Try again").assertExists()
        shot("failed-with-lists")

        chip("In progress").performClick()
        waitForText("Reply to the invoice question from Finance")
        compose.onNodeWithText(REASON).assertExists()
    }

    @Test
    fun aFailedReadWithACardOpenShowsTheReasonAboveTheCardAndTryAgainReadsAgain() {
        val copy = copy()
        show(copy)
        waitForText("Send the updated pricing deck")
        chip("In progress").performClick()
        waitForText("Reply to the invoice question from Finance")
        compose.onNode(hasText("Reply to the invoice question from Finance") and hasClickAction()).performClick()
        waitForText("Construct is working on it.")
        compose.onAllNodesWithText(REASON).assertCountEquals(0)

        copy.hold(Outcome.Failed(REASON))
        waitForText(REASON)
        compose.onNodeWithText("Try again").assertExists()
        compose.onNodeWithText("Construct is working on it.").assertExists()
        // The reason is above the card, not under it or over it.
        val reasonTop =
            compose
                .onNodeWithText(REASON)
                .fetchSemanticsNode()
                .boundsInRoot.top
        val cardTop =
            compose
                .onNodeWithText("Construct is working on it.")
                .fetchSemanticsNode()
                .boundsInRoot.top
        assertTrue(reasonTop < cardTop, "the reason ($reasonTop) is above the card ($cardTop)")
        shot("failed-with-card")

        // Try again reads again: while the copy still fails the reason stays, and the card stays open under it.
        val before = reads.get()
        compose.onNodeWithText("Try again").performClick()
        compose.waitUntil(WAIT_MS) { reads.get() > before }
        waitForText(REASON)
        compose.onNodeWithText("Construct is working on it.").assertExists()

        // When the copy can be read, the reason and the button go, and the card is still the one that was open.
        copy.hold(Outcome.Ok(SuggestionSample.all))
        waitForNoText(REASON)
        compose.onAllNodesWithText("Try again").assertCountEquals(0)
        compose.onNodeWithText("Construct is working on it.").assertExists()
    }

    /** A new suggestion that also has the computer's "Add as my item", and a finished one that is still open. */
    private val withAddItem =
        SuggestionSample.newOne.copy(
            choices =
                SuggestionSample.newOne.choices +
                    SuggestionChoice("add_item", "Add as my item", "Makes it yours."),
        )
    private val finishedOpen = SuggestionSample.done.copy(state = STATE_OPEN)

    @Test
    fun whenTheComputerTakesTheCallsEachOptionIsAButtonAndAddAsMyItemIsNotOffered() {
        show(copy(Outcome.Ok(listOf(withAddItem, SuggestionSample.inProgress, SuggestionSample.done))), Acts())
        waitForText("Send the updated pricing deck")
        compose.onNode(hasText("Send the updated pricing deck") and hasClickAction()).performClick()
        waitForText("What Construct can do")

        compose.onNode(hasText("Do it") and hasClickAction()).assertIsEnabled()
        compose.onNode(hasText("Create task") and hasClickAction()).assertIsEnabled()
        compose.onNode(hasText("Dismiss") and hasClickAction()).assertIsEnabled()
        compose.onNodeWithText("Puts the suggestion away.").assertExists()
        compose.onAllNodesWithText("Add as my item").assertCountEquals(0)
        compose.onAllNodesWithText("Close").assertCountEquals(0)
        shot("card-new-buttons")
    }

    @Test
    fun withoutTheCallsTheOptionsAreOnlyReadAsBefore() {
        show(copy(), Acts(offered = false))
        waitForText("Send the updated pricing deck")
        compose.onNode(hasText("Send the updated pricing deck") and hasClickAction()).performClick()
        waitForText("What Construct can do")

        compose.onNodeWithText("Do it").assertExists()
        compose.onAllNodes(hasText("Do it") and hasClickAction()).assertCountEquals(0)
        compose.onAllNodes(hasText("Dismiss") and hasClickAction()).assertCountEquals(0)
    }

    @Test
    fun pressingAnOptionAsksTheComputerAndTheButtonsWaitForTheAnswer() {
        val acts = Acts().apply { gate = CompletableDeferred() }
        show(copy(), acts)
        waitForText("Send the updated pricing deck")
        compose.onNode(hasText("Send the updated pricing deck") and hasClickAction()).performClick()
        waitForText("What Construct can do")

        compose.onNode(hasText("Create task") and hasClickAction()).performClick()
        compose.waitUntil(WAIT_MS) { acts.calls.isNotEmpty() }
        compose.onNode(hasText("Do it") and hasClickAction()).assertIsNotEnabled()
        compose.onNode(hasText("Dismiss") and hasClickAction()).assertIsNotEnabled()

        acts.gate?.complete(Unit)
        compose.waitUntil(WAIT_MS) {
            runCatching { compose.onNode(hasText("Do it") and hasClickAction()).assertIsEnabled() }.isSuccess
        }
        assertEquals(listOf("run s-pricing create_task"), acts.calls)
    }

    @Test
    fun dismissingAsksTheComputerToDismiss() {
        val acts = Acts()
        show(copy(), acts)
        waitForText("Send the updated pricing deck")
        compose.onNode(hasText("Send the updated pricing deck") and hasClickAction()).performClick()
        waitForText("What Construct can do")

        compose.onNode(hasText("Dismiss") and hasClickAction()).performClick()

        compose.waitUntil(WAIT_MS) { acts.calls.isNotEmpty() }
        assertEquals(listOf("settle s-pricing DISMISS"), acts.calls)
    }

    @Test
    fun aRefusalIsToldUnderTheButtonsAndTheCardStays() {
        val acts = Acts().apply { outcome = Outcome.Failed("a run is going on it") }
        show(copy(), acts)
        waitForText("Send the updated pricing deck")
        compose.onNode(hasText("Send the updated pricing deck") and hasClickAction()).performClick()
        waitForText("What Construct can do")

        compose.onNode(hasText("Do it") and hasClickAction()).performClick()

        waitForText("That did not work: a run is going on it")
        compose.onNode(hasText("Do it") and hasClickAction()).assertIsEnabled()
        shot("card-new-refused")
    }

    @Test
    fun aFinishedSuggestionThatIsStillOpenHasCloseAndAClosedOneHasNot() {
        val acts = Acts()
        show(copy(Outcome.Ok(listOf(finishedOpen, SuggestionSample.newOne))), acts)
        waitForText("Send the updated pricing deck")
        chip("Done").performClick()
        waitForText("Review the release notes")
        compose.onNode(hasText("Review the release notes") and hasClickAction()).performClick()
        waitForText("Construct’s final message")
        shot("card-done-close")

        compose.onNode(hasText("Close") and hasClickAction()).performClick()

        compose.waitUntil(WAIT_MS) { acts.calls.isNotEmpty() }
        assertEquals(listOf("settle s-review CLOSE"), acts.calls)
    }

    @Test
    fun aClosedSuggestionHasNoCloseButton() {
        show(copy(), Acts())
        waitForText("Send the updated pricing deck")
        chip("Done").performClick()
        waitForText("Review the release notes")
        compose.onNode(hasText("Review the release notes") and hasClickAction()).performClick()
        waitForText("Construct’s final message")

        compose.onAllNodes(hasText("Close") and hasClickAction()).assertCountEquals(0)
    }

    @Test
    fun theBarOverTheChatHasALightbulbWithTheNumberOfNewOnesAndThePageHasABackArrow() {
        compose.setContent {
            ConstructTheme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    Column {
                        for (count in listOf(NONE_NEW, NEW_ONES, NINE_NEW, MANY_NEW)) {
                            DesignTopBar(
                                title = "Chat",
                                leading = {
                                    ChatHistoryButton {}
                                    SuggestionsButton(count, {})
                                },
                            )
                        }
                        DesignTopBar(title = "Suggestions", onBack = {})
                    }
                }
            }
        }
        // No number when none is new; the number is in the name of the button; nine shows "9" and over nine "9+".
        compose.onNode(hasContentDescription("Suggestions") and hasClickAction()).assertExists()
        compose.onNodeWithContentDescription("Suggestions, $NEW_ONES new").assertExists()
        compose.onNodeWithContentDescription("Suggestions, $NINE_NEW new").assertExists()
        compose.onNodeWithContentDescription("Suggestions, $MANY_NEW new").assertExists()
        compose.onNodeWithContentDescription("Back").assertExists()
        compose.onNodeWithText("$NEW_ONES", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("$NINE_NEW", useUnmergedTree = true).assertExists()
        compose.onNodeWithText("$NINE_NEW+", useUnmergedTree = true).assertExists()
        // The badge is drawn but not read a second time, so no text node of it is in what a screen reader walks.
        compose.onAllNodesWithText("$NINE_NEW+").assertCountEquals(0)
        compose.onAllNodesWithText("$NINE_NEW").assertCountEquals(0)
        compose.onAllNodesWithText("$NEW_ONES").assertCountEquals(0)
        shot("bars")
    }

    @Test
    fun backGoesFromTheCardToTheListAndFromTheListToTheChat() {
        val copy = copy()
        lateinit var model: SuggestionsViewModel
        compose.runOnUiThread { model = SuggestionsViewModel(copy) }
        compose.setContent {
            ConstructTheme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    Chat(model)
                }
            }
        }
        waitForText("The chat")
        compose.onNodeWithContentDescription("Suggestions, 1 new").assertExists()
        shot("back-chat")

        // Opening the page reads the copy again.
        val before = reads.get()
        compose.onNodeWithContentDescription("Suggestions, 1 new").performClick()
        waitForText("Send the updated pricing deck")
        compose.waitUntil(WAIT_MS) { reads.get() > before }
        compose.onAllNodesWithText("The chat").assertCountEquals(0)

        compose.onNode(hasText("Send the updated pricing deck") and hasClickAction()).performClick()
        waitForText("What Construct can do")
        shot("back-card")

        // The page's own view model words the times by the real clock, so the list is told by its row, not its time.
        pressBack()
        waitForNoText("What Construct can do")
        compose.onNode(hasText("Send the updated pricing deck") and hasClickAction()).assertExists()
        shot("back-list")

        pressBack()
        waitForText("The chat")
        compose.onAllNodesWithText("Send the updated pricing deck").assertCountEquals(0)
    }

    /** The Chat tab as the app has it: the lightbulb opens the page, which has the Back arrow and the system Back. */
    @Composable
    private fun Chat(model: SuggestionsViewModel) {
        val page = rememberSuggestionsPage(model, onChat = true, inHistory = false)
        val holder = model.holder
        Column {
            if (page.open) {
                DesignTopBar(title = "Suggestions", onBack = page.back)
                SuggestionsScreen(
                    page.state,
                    onRefresh = holder::refresh,
                    onGroup = holder::showGroup,
                    onOpen = holder::open,
                    onChoose = holder::choose,
                    onClose = holder::close,
                )
            } else {
                DesignTopBar(title = "Chat", leading = { SuggestionsButton(page.state.newCount, page.show) })
                Text("The chat")
            }
        }
    }

    private companion object {
        const val NONE_NEW = 0
        const val NEW_ONES = 3
        const val NINE_NEW = 9
        const val MANY_NEW = 12
        const val REASON = "The copy on the phone could not be read."
        const val NOW = "2026-01-03T10:40:00Z"
        const val WAIT_MS = 10_000L
        const val CAPTURE_TRIES = 8
        const val CAPTURE_PAUSE_MS = 2_000L
    }
}
