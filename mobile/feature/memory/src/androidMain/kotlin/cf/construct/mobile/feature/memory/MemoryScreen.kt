package cf.construct.mobile.feature.memory

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.ButtonTone
import cf.construct.mobile.core.designsystem.ChipRow
import cf.construct.mobile.core.designsystem.DesignButton
import cf.construct.mobile.core.designsystem.DesignChip
import cf.construct.mobile.core.designsystem.DesignIcons
import cf.construct.mobile.core.designsystem.DesignSearch
import cf.construct.mobile.core.designsystem.EmptyState
import cf.construct.mobile.core.designsystem.SectionLabel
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
            ThingPageScreen(page, onOpen, onBack, onAsk = onAsk)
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
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(Spacing.L.dp),
    ) {
        item { DesignSearch(state.search, onSearch, searchHint(state.total)) }
        item { Kinds(state, onKind, Modifier.padding(top = Spacing.L.dp)) }
        if (state.sections.isEmpty()) {
            item {
                EmptyState(
                    "Nothing found",
                    nothingFoundText(state.search),
                    Modifier.padding(top = Spacing.L.dp),
                    icon = DesignIcons.search,
                )
            }
        }
        state.sections.forEach { section ->
            item(key = "section-${section.kind}") {
                SectionLabel(
                    sectionLabel(section.kind, section.rows.size),
                    Modifier.padding(top = Spacing.L.dp),
                )
            }
            itemsIndexed(section.rows, key = { _, row -> row.id }) { index, row ->
                ThingCard(row, onOpen, Modifier.padding(top = if (index == 0) Spacing.S.dp else CARD_GAP.dp))
            }
        }
        item { LearnsFromNote(onOpenSettings, Modifier.padding(top = Spacing.L.dp)) }
    }
}

/** The space between two cards of a section. */
private const val CARD_GAP = 10

/** The chips: All, then one for each kind with how many things it has. The chip of the kind shown alone gives All. */
@Composable
private fun Kinds(
    state: MemoryState,
    onKind: (String?) -> Unit,
    modifier: Modifier = Modifier,
) {
    ChipRow(modifier) {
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
