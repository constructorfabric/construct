package cf.construct.mobile.android

import android.graphics.Bitmap
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.test.platform.app.InstrumentationRegistry
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.designsystem.DesignTopBar
import cf.construct.mobile.feature.chat.ChatHistoryButton
import cf.construct.mobile.feature.suggestions.SuggestionsButton
import cf.construct.mobile.feature.suggestions.SuggestionsHolder
import cf.construct.mobile.feature.suggestions.SuggestionsScreen
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.datetime.TimeZone
import org.junit.After
import org.junit.Rule
import java.io.File
import kotlin.test.Test
import kotlin.time.Instant

/**
 * The Suggestions page on the emulator over the three example suggestions of the fake: the three lists and the card
 * of one in each. The real state holder runs behind the real screen, with a fixed clock so the words are the same on
 * every run. A run that passes `suggestionsTheme` also saves a picture of each state for the pull request.
 */
class SuggestionsPageTest {
    @get:Rule
    val compose = createComposeRule()

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val theme = InstrumentationRegistry.getArguments().getString("suggestionsTheme")

    private fun show() {
        val construct = FakeConstruct(scope)
        lateinit var holder: SuggestionsHolder
        compose.runOnUiThread {
            holder = SuggestionsHolder(construct, scope, { Instant.parse(NOW) }, { TimeZone.UTC })
        }
        compose.setContent {
            ConstructTheme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    val state by holder.state.collectAsState()
                    SuggestionsScreen(
                        state,
                        onRefresh = holder::refresh,
                        onGroup = holder::showGroup,
                        onOpen = holder::open,
                    )
                }
            }
        }
    }

    private fun waitForText(text: String) =
        compose.waitUntil(WAIT_MS) { compose.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty() }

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

    private fun chip(label: String) = compose.onNode(hasText(label, substring = true) and hasClickAction())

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
    fun theBarOverTheChatHasALightbulbWithTheNumberOfNewOnesAndThePageHasABackArrow() {
        compose.setContent {
            ConstructTheme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    Column {
                        DesignTopBar(
                            title = "Chat",
                            leading = {
                                ChatHistoryButton {}
                                SuggestionsButton(NEW_ONES, {})
                            },
                        )
                        DesignTopBar(title = "Suggestions", onBack = {})
                    }
                }
            }
        }
        compose.onNodeWithContentDescription("Suggestions, $NEW_ONES new").assertExists()
        compose.onNodeWithContentDescription("Back").assertExists()
        shot("bars")
    }

    private companion object {
        const val NEW_ONES = 3
        const val NOW = "2026-01-03T10:40:00Z"
        const val WAIT_MS = 10_000L
        const val CAPTURE_TRIES = 5
        const val CAPTURE_PAUSE_MS = 1_000L
    }
}
