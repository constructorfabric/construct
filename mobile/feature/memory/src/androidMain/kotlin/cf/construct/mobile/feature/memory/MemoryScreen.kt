package cf.construct.mobile.feature.memory

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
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
import cf.construct.mobile.core.designsystem.DesignSearch
import cf.construct.mobile.core.designsystem.EmptyState
import cf.construct.mobile.core.designsystem.Segmented
import cf.construct.mobile.core.designsystem.Spacing

/**
 * Shows [state] and loads nothing: Work and Personal, the chips of the kinds with their counts, a search by name
 * and the things as cards. A failed read shows its reason above what is already on screen, with a button that
 * calls [onRefresh]. The time of the last sync and the computer being off are told by the frame of the page.
 */
@Composable
fun MemoryScreen(
    state: MemoryState,
    onRefresh: () -> Unit,
    onSpace: (MemorySpace) -> Unit,
    onKind: (String) -> Unit,
    onSearch: (String) -> Unit,
    modifier: Modifier = Modifier,
    onOpen: (String) -> Unit = {},
    onBack: () -> Unit = {},
) {
    val page = state.page
    if (page != null) {
        ThingPageScreen(page, onOpen, onBack, modifier)
        return
    }
    Column(modifier.fillMaxSize()) {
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
                Content(state, onSpace, onKind, onSearch, onOpen)
            }
        }
    }
}

@Composable
private fun Content(
    state: MemoryState,
    onSpace: (MemorySpace) -> Unit,
    onKind: (String) -> Unit,
    onSearch: (String) -> Unit,
    onOpen: (String) -> Unit,
) {
    val kind = state.kind
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding =
            androidx.compose.foundation.layout
                .PaddingValues(Spacing.L.dp),
        verticalArrangement = Arrangement.spacedBy(Spacing.M.dp),
    ) {
        item {
            Segmented(
                MemorySpace.entries.map { it to spaceLabel(it) },
                state.space,
                onSpace,
            )
        }
        if (kind == null) {
            item { EmptyState("Nothing in ${spaceLabel(state.space)} yet", null) }
            return@LazyColumn
        }
        item { DesignSearch(state.search, onSearch, searchHint(kind, state.space)) }
        item {
            ChipRow {
                state.tabs.forEach { tab ->
                    DesignChip(
                        label = tabLabel(tab.kind, state.space),
                        selected = tab.kind == kind,
                        onClick = { onKind(tab.kind) },
                        count = tab.count,
                    )
                }
            }
        }
        if (state.rows.isEmpty()) {
            item { EmptyState("Nothing found", "Nothing matches \"${state.search.trim()}\".") }
        }
        items(state.rows, key = { it.id }) { row -> ThingCard(row, onOpen) }
    }
}
