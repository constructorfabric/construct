package cf.construct.mobile.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.DesignTopBar
import cf.construct.mobile.feature.status.SyncNoticeLabel
import cf.construct.mobile.feature.status.SyncNoticeRow
import cf.construct.mobile.feature.status.SyncState

/**
 * The frame every page sits in: the navigation bar, a top app bar when the page has actions or is one step down,
 * and the notice of the sync: "not reachable" above the page's own content, and "Syncing with your computer." and
 * "Synced just now" over it, so that the page does not move for them. When all is fine the notice is not there. No
 * page draws its title: the navigation bar says where the person is, and TalkBack reads the title as a heading.
 * [content] draws the selected page.
 *
 * A page that is itself one step down (the chats' history) gives [onPageBack] for the Back arrow, and [pageTitle]
 * for TalkBack in place of the name of the page. [pageLeading] puts actions next to the arrow, at the start.
 * [badges] puts a count on a tab: the Memory tab says how many open items are overdue.
 */
@Composable
fun AppFrame(
    sync: SyncState,
    onTryAgain: () -> Unit,
    selected: Page,
    onSelect: (Page) -> Unit,
    modifier: Modifier = Modifier,
    hasActions: Boolean = false,
    onPageBack: (() -> Unit)? = null,
    pageTitle: String? = null,
    pageLeading: @Composable RowScope.() -> Unit = {},
    pageActions: @Composable RowScope.() -> Unit = {},
    badges: Map<Page, Int> = emptyMap(),
    computerContent: @Composable (ComputerPage, (ComputerPage) -> Unit) -> Unit,
    content: @Composable (Page, () -> Unit) -> Unit,
) {
    var computer by rememberSaveable { mutableStateOf<ComputerPage?>(null) }
    val detail = computer
    val goBack = { computer = if (detail == ComputerPage.Overview) null else ComputerPage.Overview }
    BackHandler(enabled = detail != null, onBack = goBack)
    // The Glasshouse page is a browser: its address bar takes the place of the bar.
    val hasBar = selected != Page.Glasshouse && (detail != null || hasActions || onPageBack != null)
    Scaffold(
        modifier = modifier,
        containerColor = MaterialTheme.colorScheme.background,
        topBar = {
            if (hasBar) FrameBar(detail, selected, goBack, onPageBack, pageTitle, pageLeading, pageActions)
        },
        bottomBar = { if (detail == null) PageBar(selected, onSelect, badges) },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding)) {
            // The Glasshouse page and the pages one step down (the Computer page) tell nothing of the sync.
            val tellsSync = detail == null && selected != Page.Glasshouse
            if (tellsSync) {
                SyncNoticeRow(sync.notice, sync.lastSyncedAt, onTryAgain, Modifier.fillMaxWidth())
            }
            Box(Modifier.fillMaxWidth().weight(1f)) {
                if (detail == null) {
                    content(selected) { computer = ComputerPage.Overview }
                } else {
                    computerContent(detail) { computer = it }
                }
                if (!hasBar) PageHeading(detail?.title ?: stringResource(selected.title))
                if (tellsSync) SyncNoticeLabel(sync.notice, Modifier.align(Alignment.TopCenter))
            }
        }
    }
}

/** The top app bar: the Computer page's own while it is open, else the selected page's. */
@Composable
private fun FrameBar(
    detail: ComputerPage?,
    selected: Page,
    goBack: () -> Unit,
    onPageBack: (() -> Unit)?,
    pageTitle: String?,
    pageLeading: @Composable RowScope.() -> Unit,
    pageActions: @Composable RowScope.() -> Unit,
) {
    DesignTopBar(
        title = detail?.title ?: pageTitle ?: stringResource(selected.title),
        onBack = if (detail != null) goBack else onPageBack,
        statusBarInset = true,
        leading = { if (detail == null) pageLeading() },
        actions = { if (detail == null) pageActions() },
    )
}

/** The title of a page that has no bar, kept for TalkBack as a heading at the top of the page: nothing is drawn. */
@Composable
private fun PageHeading(title: String) {
    Spacer(
        Modifier.size(1.dp).semantics {
            contentDescription = title
            heading()
        },
    )
}

/** The icon of a tab, with the count of what is overdue on it when there is any. */
@Composable
private fun PageIcon(
    page: Page,
    count: Int,
) {
    if (count <= 0) {
        Icon(page.icon, contentDescription = null)
        return
    }
    BadgedBox(badge = { Badge { Text(count.toString()) } }) { Icon(page.icon, contentDescription = null) }
}

enum class ComputerPage(
    val title: String,
) {
    Overview("Status"),
    Manual("Pair with a computer"),
    Scan("Scan QR code"),
}

@Composable
private fun PageBar(
    selected: Page,
    onSelect: (Page) -> Unit,
    badges: Map<Page, Int>,
) {
    Column {
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
        NavigationBar(containerColor = MaterialTheme.colorScheme.surface, tonalElevation = 0.dp) {
            for (page in Page.entries) {
                val active = page == selected
                val count = badges[page] ?: 0
                val title = stringResource(page.title)
                NavigationBarItem(
                    selected = active,
                    // The item hides its icon from TalkBack, so the count is said on the item itself. TalkBack reads
                    // a description in place of the tab's text, so the description names the tab too.
                    modifier =
                        if (count > 0) {
                            Modifier.semantics { contentDescription = "$title, $count overdue" }
                        } else {
                            Modifier
                        },
                    onClick = { onSelect(page) },
                    icon = { PageIcon(page, count) },
                    // The active page is told apart by the pill and a heavier label, not by colour alone.
                    label = {
                        Text(
                            stringResource(page.title),
                            fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium,
                            maxLines = 1,
                        )
                    },
                    colors =
                        NavigationBarItemDefaults.colors(
                            selectedIconColor = MaterialTheme.colorScheme.onSecondaryContainer,
                            selectedTextColor = MaterialTheme.colorScheme.onBackground,
                            indicatorColor = MaterialTheme.colorScheme.secondaryContainer,
                            unselectedIconColor = MaterialTheme.colorScheme.onSurfaceVariant,
                            unselectedTextColor = MaterialTheme.colorScheme.onSurfaceVariant,
                        ),
                )
            }
        }
    }
}
