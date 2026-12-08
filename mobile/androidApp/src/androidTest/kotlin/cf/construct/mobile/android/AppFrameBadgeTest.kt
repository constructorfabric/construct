package cf.construct.mobile.android

import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import cf.construct.mobile.feature.status.SyncState
import org.junit.Rule
import kotlin.test.Test
import kotlin.test.assertTrue

/** The count on a tab of the navigation bar: the Memory tab says how many open items are overdue. */
class AppFrameBadgeTest {
    @get:Rule
    val compose = createComposeRule()

    private fun show(badges: Map<Page, Int>) =
        compose.setContent {
            ConstructTheme {
                AppFrame(
                    sync = SyncState(),
                    onTryAgain = {},
                    selected = Page.Chat,
                    onSelect = {},
                    badges = badges,
                    computerContent = { _, _ -> },
                ) { _, _ -> }
            }
        }

    /** TalkBack reads a description in place of the tab's text, so the description says the tab's name too. */
    @Test
    fun theMemoryTabCountsWhatIsOverdueAndKeepsItsName() {
        show(mapOf(Page.Memory to 2))

        compose.onNodeWithContentDescription("Memory, 2 overdue").assertExists()
    }

    @Test
    fun aTabWithNothingOverdueHasNoCount() {
        show(mapOf(Page.Memory to 0))

        assertTrue(
            compose
                .onAllNodesWithContentDescription("overdue", substring = true)
                .fetchSemanticsNodes()
                .isEmpty(),
        )
    }
}
