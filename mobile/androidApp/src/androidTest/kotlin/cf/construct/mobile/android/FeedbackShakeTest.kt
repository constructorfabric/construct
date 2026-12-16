package cf.construct.mobile.android

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import org.junit.Rule
import org.junit.Test
import kotlin.test.assertEquals

/**
 * The shake on the real activity: it opens the feedback sheet on the page the person is on, and never on Glasshouse.
 * The test asks the activity for the shake the accelerometer's listener would give, so it is red when the page the
 * app reports to the shake is not the page on screen.
 */
class FeedbackShakeTest {
    @get:Rule
    val compose = createAndroidComposeRule<MainActivity>()

    private fun shake() {
        compose.runOnUiThread { compose.activity.onShake() }
        compose.waitForIdle()
    }

    private fun sheets() = compose.onAllNodesWithTagCount("feedback-title")

    @Test
    fun aShakeOpensTheSheetOnTheChatPageAndNotOnGlasshouse() {
        shake()
        compose.waitUntil(WAIT_MS) { sheets() == 1 }
        compose.onNodeWithTag("feedback-title").assertIsDisplayed()
        compose.onNodeWithText("Cancel").performClick()
        compose.waitUntil(WAIT_MS) { sheets() == 0 }

        PageDriver(compose).openGlasshouse()
        shake()
        // A sheet would be there within a moment: the screenshot is encoded off the main thread first.
        Thread.sleep(SETTLE_MS)
        compose.waitForIdle()
        assertEquals(0, sheets())
    }

    private companion object {
        const val WAIT_MS = 10_000L
        const val SETTLE_MS = 2_000L
    }
}

private fun androidx.compose.ui.test.junit4.ComposeTestRule.onAllNodesWithTagCount(tag: String): Int =
    onAllNodes(
        androidx.compose.ui.test
            .hasTestTag(tag),
    ).fetchSemanticsNodes().size
