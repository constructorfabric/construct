package cf.construct.mobile.feature.memory

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.ButtonTone
import cf.construct.mobile.core.designsystem.DesignButton
import cf.construct.mobile.core.designsystem.DesignChip
import cf.construct.mobile.core.designsystem.DesignSearch
import cf.construct.mobile.core.designsystem.EmptyState
import cf.construct.mobile.core.designsystem.Spacing

/**
 * Shows [state] and loads nothing: a search, the chips of the kinds with their counts and the things as cards, a
 * section for each kind; a thing opened slides in over it. A failed read shows its reason above what is already on
 * screen, with a button that calls [onRefresh]. The time of the last sync and the computer being off are told by the
 * frame of the page.
 */
@Composable
fun MemoryScreen(
    state: MemoryState,
    onRefresh: () -> Unit,
    onKind: (String?) -> Unit,
    onSearch: (String) -> Unit,
    modifier: Modifier = Modifier,
    onOpen: (String) -> Unit = {},
    onBack: () -> Unit = {},
    onOpenSettings: () -> Unit = {},
    onAsk: (String) -> Unit = {},
) {
    // The list with the pages opened over it, each sliding in and out as an Android page does.
    MemoryStack(state.pages, onBack, modifier) { pages ->
        val page = pages.lastOrNull()
        if (page == null) {
            MemoryList(state, onRefresh, onKind, onSearch, onOpen, onOpenSettings)
        } else {
            ThingPageScreen(page, onOpen, onBack, onAsk = onAsk, onOpenSettings = onOpenSettings)
        }
    }
}

/** The list: the search, the chips and the cards, or why there are none. */
@Composable
private fun MemoryList(
    state: MemoryState,
    onRefresh: () -> Unit,
    onKind: (String?) -> Unit,
    onSearch: (String) -> Unit,
    onOpen: (String) -> Unit,
    onOpenSettings: () -> Unit,
) {
    Column(Modifier.fillMaxSize()) {
        if (state.failure != null) {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = Spacing.L.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(state.failure, Modifier.weight(1f), color = MaterialTheme.colorScheme.error)
                DesignButton("Try again", onRefresh, tone = ButtonTone.Ghost, small = true)
            }
        }
        when {
            state.loading && state.facts.isEmpty() -> {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
            }

            // A first read that failed has nothing to show but its reason, above.
            state.failure != null && state.facts.isEmpty() -> {
                Unit
            }

            state.nothingLearned -> {
                EmptyState(
                    "Nothing is learned yet",
                    "What Construct learns about your work and life shows here.",
                )
            }

            else -> {
                Content(state, onKind, onSearch, onOpen, onOpenSettings)
            }
        }
    }
}

@Composable
private fun Content(
    state: MemoryState,
    onKind: (String?) -> Unit,
    onSearch: (String) -> Unit,
    onOpen: (String) -> Unit,
    onOpenSettings: () -> Unit,
) {
    val side = Modifier.padding(horizontal = Spacing.L.dp)
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(top = Spacing.M.dp, bottom = Spacing.XL.dp),
    ) {
        item { DesignSearch(state.search, onSearch, searchHint(state.total), side, ThingIcons.search) }
        item { Kinds(state, onKind, Modifier.padding(top = CHIPS_ABOVE.dp)) }
        if (state.sections.isEmpty()) {
            item {
                EmptyState(
                    "Nothing found",
                    nothingFoundText(state.search),
                    Modifier.padding(top = Spacing.L.dp),
                    icon = ThingIcons.search,
                )
            }
        }
        state.sections.forEachIndexed { number, section ->
            item(key = "section-${section.kind}") {
                // The first label is a little lower: the row of chips has a small space of its own under it.
                GroupLabel(
                    sectionLabel(section.kind, section.rows.size),
                    side.padding(top = if (number == 0) FIRST_LABEL_ABOVE.dp else LABEL_ABOVE.dp),
                )
            }
            itemsIndexed(section.rows, key = { _, row -> row.id }) { index, row ->
                ThingCard(row, onOpen, side.padding(top = if (index == 0) Spacing.S.dp else MemoryGaps.cards))
            }
        }
        item { LearnsFromNote(onOpenSettings, side.padding(top = Spacing.L.dp)) }
    }
}

/** The space above the chips, above the first label under them and above every other label. */
private const val CHIPS_ABOVE = 18
private const val FIRST_LABEL_ABOVE = 22
private const val LABEL_ABOVE = 20

/** The chips: All, then one for each kind with how many things it has. The chip of the kind shown alone gives All. */
@Composable
private fun Kinds(
    state: MemoryState,
    onKind: (String?) -> Unit,
    modifier: Modifier = Modifier,
) {
    // The row scrolls to the edges of the screen, past the sides of the page.
    Row(
        modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = Spacing.L.dp),
        horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
    ) {
        DesignChip(label = "All", selected = state.kind == null, onClick = { onKind(null) })
        state.tabs.forEach { tab ->
            DesignChip(
                label = tabLabel(tab.kind),
                selected = tab.kind == state.kind,
                onClick = { onKind(if (tab.kind == state.kind) null else tab.kind) },
                count = tab.count,
            )
        }
    }
}
