package cf.construct.mobile.android

import android.graphics.Bitmap
import androidx.activity.BackEventCompat
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performFirstLinkClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeUp
import androidx.test.platform.app.InstrumentationRegistry
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.database.SyncRecord
import cf.construct.mobile.feature.memory.MemoryHolder
import cf.construct.mobile.feature.memory.MemoryScreen
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Rule
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * The Memory page on the emulator over the large example profile of the fake: every kind, one kind alone, a search that
 * finds things and one that finds none. The real state holder runs behind the real screen. A run that passes
 * `memoryTheme` also saves a picture of each state for the pull request.
 */
class MemoryPageTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val theme = InstrumentationRegistry.getArguments().getString("memoryTheme")

    private lateinit var holder: MemoryHolder

    private fun show(onAsk: (String) -> Unit = {}) {
        val construct = FakeConstruct(scope).apply { useExampleProfile() }
        compose.runOnUiThread { holder = MemoryHolder(construct, scope, { SyncRecord() }) }
        compose.setContent {
            ConstructTheme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    val state by holder.state.collectAsState()
                    MemoryScreen(
                        state,
                        holder::refresh,
                        holder::chooseKind,
                        holder::search,
                        onOpen = holder::openThing,
                        onBack = holder::back,
                        onAsk = onAsk,
                    )
                }
            }
        }
        compose.runOnUiThread { holder.refresh() }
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
                "memory-shots",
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

    @After
    fun stop() = scope.cancel()

    @Test
    fun everyKindIsAGroupOfCardsAndAChipPicksOneKind() {
        show()
        waitForText("Projects · 9")
        compose.onNode(hasText("Products") and hasClickAction()).assertExists()
        compose.onNodeWithText("Construct onboarding").assertExists()
        compose.onAllNodesWithText("Last worked on").onFirst().assertExists()
        shot("memory")

        compose.onNode(hasText("Projects") and hasClickAction()).performClick()
        waitForText("Projects · 9")
        shot("memory-kind")

        compose.onNode(hasText("Products") and hasClickAction()).performClick()
        waitForText("Products · 4")
        waitForNoText("Projects · 9")

        compose.onNode(hasText("Products") and hasClickAction()).performClick()
        waitForText("Projects · 9")
    }

    @Test
    fun aSearchKeepsTheThingsItFindsAndSaysSoWhenItFindsNone() {
        show()
        waitForText("Projects · 9")

        compose.onNode(hasSetTextAction()).performTextInput("roadmap")
        waitForText("Projects · 1")
        waitForText("Activities · 1")
        compose.onNodeWithText("Roadmap reviews").assertExists()
        shot("memory-search")

        compose.onNode(hasSetTextAction()).performTextReplacement("zzzz")
        waitForText("Nothing found")
        shot("memory-nothing")
    }

    /**
     * A project, a person and a company open their pages from the list. A page is shot at its top and after each of
     * four swipes up, and Back returns to the list with its search.
     */
    @Test
    fun aThingOpensItsPageAndBackReturnsToTheList() {
        show()
        waitForText("Projects · 9")
        for ((query, kind) in listOf("Q1 roadmap" to "project", "Maria Lopez" to "person", "Recallio" to "company")) {
            compose.onNode(hasSetTextAction()).performTextReplacement(query)
            // The search box holds the query too: the card is the node with that text that is not the box.
            val card = hasText(query) and hasClickAction() and !hasSetTextAction()
            compose.waitUntil(WAIT_MS) { compose.onAllNodes(card).fetchSemanticsNodes().isNotEmpty() }
            compose.onAllNodes(card).onFirst().performClick()
            waitForText("Summary")
            // The page slides in over the list; once it is in, the page is the one thing that scrolls.
            compose.waitForIdle()
            shot("thing-$kind-0")
            repeat(SWIPES) { step ->
                compose.onNode(hasScrollAction()).performTouchInput { swipeUp() }
                shot("thing-$kind-${step + 1}")
            }
            compose.onNodeWithContentDescription("Back").performClick()
            compose.waitUntil(WAIT_MS) { compose.onAllNodes(hasSetTextAction()).fetchSemanticsNodes().isNotEmpty() }
        }
    }

    @Test
    fun askConstructOnAThingsPageAsksAboutThatThing() {
        val asked = mutableListOf<String>()
        show { asked += it }
        waitForText("Projects · 9")

        compose.onNodeWithText("Construct onboarding").performClick()
        waitForText("Ask Construct")
        shot("memory-thing")
        compose.onNode(hasText("Ask Construct") and hasClickAction()).performClick()

        compose.waitForIdle()
        assertEquals(listOf("Construct onboarding"), asked)
    }

    @Test
    fun askConstructInTheMenuOfAThingAsksAboutThatThing() {
        val asked = mutableListOf<String>()
        show { asked += it }
        waitForText("Projects · 9")
        compose.onNodeWithText("Construct onboarding").performClick()
        waitForText("Ask Construct")
        waitForNoText("Projects · 9")

        compose.onNodeWithContentDescription("More").performClick()
        // The page has the button too: the one of the menu comes with it.
        compose.waitUntil(WAIT_MS) { compose.onAllNodesWithText("Ask Construct").fetchSemanticsNodes().size == 2 }
        shot("memory-thing-menu")
        compose.onAllNodesWithText("Ask Construct")[1].performClick()

        compose.waitUntil(WAIT_MS) { asked.isNotEmpty() }
        assertEquals(listOf("Construct onboarding"), asked)
        compose.waitUntil(WAIT_MS) { compose.onAllNodesWithText("Ask Construct").fetchSemanticsNodes().size == 1 }
    }

    private fun openTheProject() {
        show()
        waitForText("Projects · 9")
        compose.onNodeWithText("Construct onboarding").performClick()
        waitForText("Ask Construct")
        waitForNoText("Projects · 9")
    }

    /** The line that says what Daniel does on the project: his name in it is a link to his page. */
    private fun danielsWork() = compose.onNodeWithText("Daniel Kim — ", substring = true)

    private fun scrollTo(text: String) = compose.onNode(hasScrollToNodeAction()).performScrollToNode(hasText(text))

    @Test
    fun aThingsPageSlidesInOverTheList() {
        show()
        waitForText("Projects · 9")
        compose.mainClock.autoAdvance = false

        compose.onNodeWithText("Construct onboarding").performClick()
        compose.mainClock.advanceTimeBy(HALF_A_SLIDE_MS)

        // Halfway through, the page comes in over the list, which is still there under it.
        compose.onNodeWithText("Ask Construct").assertExists()
        compose.onNodeWithText("Projects · 9").assertExists()
        compose.mainClock.autoAdvance = true
        waitForNoText("Projects · 9")
    }

    @Test
    fun backFromALinkedThingShowsThePageUnderWhereItWasLeft() {
        openTheProject()
        scrollTo("Who is working on what")
        danielsWork().performFirstLinkClick { true }
        waitForText("Backend engineer")

        compose.onNode(hasContentDescription("Back") and hasClickAction()).performClick()

        waitForNoText("Backend engineer")
        danielsWork().assertIsDisplayed()
        assertTrue(
            compose.onAllNodesWithText("Ask Construct").fetchSemanticsNodes().isEmpty(),
            "the page under went back to its top",
        )
    }

    @Test
    fun aBackGestureShowsThePageUnderItsPageAndCancellingKeepsThePage() {
        openTheProject()
        val dispatcher = compose.activity.onBackPressedDispatcher

        compose.runOnUiThread {
            dispatcher.dispatchOnBackStarted(BackEventCompat(0f, 0f, 0f, BackEventCompat.EDGE_LEFT))
            dispatcher.dispatchOnBackProgressed(BackEventCompat(GESTURE_X, 0f, HALF, BackEventCompat.EDGE_LEFT))
        }
        // While the gesture is held, the list shows under the page.
        waitForText("Projects · 9")
        compose.onNodeWithText("Ask Construct").assertExists()

        compose.runOnUiThread { dispatcher.dispatchOnBackCancelled() }
        waitForNoText("Projects · 9")
        compose.onNodeWithText("Ask Construct").assertExists()

        compose.runOnUiThread { dispatcher.onBackPressed() }
        waitForText("Projects · 9")
        waitForNoText("Ask Construct")
    }

    @Test
    fun aBackGestureCancelledAfterThePageClosedShowsThePageUnder() {
        openTheProject()
        scrollTo("Who is working on what")
        danielsWork().performFirstLinkClick { true }
        waitForText("Backend engineer")
        val dispatcher = compose.activity.onBackPressedDispatcher
        compose.runOnUiThread {
            dispatcher.dispatchOnBackStarted(BackEventCompat(0f, 0f, 0f, BackEventCompat.EDGE_LEFT))
            dispatcher.dispatchOnBackProgressed(BackEventCompat(GESTURE_X, 0f, HALF, BackEventCompat.EDGE_LEFT))
        }
        compose.waitForIdle()

        // The page closes while the gesture is held (as when a sync forgets the thing), then the gesture is cancelled:
        // the stack follows the holder, not the pages it had when the gesture began.
        compose.runOnUiThread { holder.back() }
        compose.waitForIdle()
        compose.runOnUiThread { dispatcher.dispatchOnBackCancelled() }

        waitForNoText("Backend engineer")
        danielsWork().assertIsDisplayed()
    }

    @Test
    fun theTwoMetricsOfARowAreEquallyTall() {
        openTheProject()
        scrollTo("Time to first answer")
        compose.waitForIdle()

        val tiles = compose.onAllNodesWithTag("thing-metric").fetchSemanticsNodes().map { it.boundsInRoot }
        assertEquals(4, tiles.size)
        val rows = tiles.groupBy { it.top }.values
        assertEquals(2, rows.size, "the metrics are not two to a row: $tiles")
        rows.forEach { row -> assertEquals(1, row.map { it.height }.distinct().size, "a row of two heights: $row") }
    }

    private companion object {
        const val SWIPES = 4
        const val WAIT_MS = 10_000L
        const val HALF_A_SLIDE_MS = 150L
        const val GESTURE_X = 200f
        const val HALF = 0.5f
        const val CAPTURE_TRIES = 5
        const val CAPTURE_PAUSE_MS = 1_000L
    }
}
