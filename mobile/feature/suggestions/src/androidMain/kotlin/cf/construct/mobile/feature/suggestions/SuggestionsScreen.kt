package cf.construct.mobile.feature.suggestions

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.ButtonTone
import cf.construct.mobile.core.designsystem.Chevron
import cf.construct.mobile.core.designsystem.ChipRow
import cf.construct.mobile.core.designsystem.DesignButton
import cf.construct.mobile.core.designsystem.DesignCard
import cf.construct.mobile.core.designsystem.DesignChip
import cf.construct.mobile.core.designsystem.DesignRow
import cf.construct.mobile.core.designsystem.EmptyState
import cf.construct.mobile.core.designsystem.RowDivider
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.Tone
import cf.construct.mobile.core.model.SuggestionGroup

/**
 * Shows [state] and loads nothing: the three lists (New, In progress, Done) as chips with their counts, and the
 * suggestions of the chosen list as rows; the card of one is [SuggestionCardScreen]. A failed read shows its reason
 * above what is already on screen, with a button that calls [onRefresh]. The time of the last sync and the computer
 * being off are told by the frame of the page.
 */
@Composable
fun SuggestionsScreen(
    state: SuggestionsState,
    onRefresh: () -> Unit,
    onGroup: (SuggestionGroup) -> Unit,
    onOpen: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val card = state.card
    if (card != null) {
        SuggestionCardScreen(card, modifier)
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
            !state.read && state.failure == null -> {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
            }

            // A first read that failed has nothing to show but its reason, above.
            state.read && state.total == 0 -> {
                EmptyState(
                    "No suggestions",
                    "When someone asks you for something, or you say you will do it, Construct shows it here " +
                        "with what it can do about it.",
                )
            }

            state.read -> {
                Lists(state, onGroup, onOpen)
            }
        }
    }
}

@Composable
private fun Lists(
    state: SuggestionsState,
    onGroup: (SuggestionGroup) -> Unit,
    onOpen: (String) -> Unit,
) {
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(Spacing.L.dp)) {
        item { Groups(state, onGroup) }
        if (state.rows.isEmpty()) {
            item { EmptyState(emptyText(state.group), null, Modifier.padding(top = Spacing.L.dp)) }
            return@LazyColumn
        }
        item {
            DesignCard(Modifier.padding(top = Spacing.L.dp)) {
                state.rows.forEachIndexed { index, row ->
                    if (index > 0) RowDivider()
                    SuggestionRowItem(row, onOpen)
                }
            }
        }
    }
}

/** The three lists as chips, each with how many suggestions it holds. */
@Composable
private fun Groups(
    state: SuggestionsState,
    onGroup: (SuggestionGroup) -> Unit,
) {
    ChipRow {
        for (group in SuggestionGroup.entries) {
            DesignChip(
                label = groupLabel(group),
                selected = state.group == group,
                onClick = { onGroup(group) },
                count = state.countOf(group),
            )
        }
    }
}

@Composable
private fun SuggestionRowItem(
    row: SuggestionRow,
    onOpen: (String) -> Unit,
) {
    val sub = listOf(row.latest, row.where).filter { it.isNotEmpty() }.joinToString("\n")
    DesignRow(
        title = row.title,
        sub = sub,
        subMaxLines = ROW_LINES,
        onClick = { onOpen(row.id) },
        trail = {
            if (row.note != RowNote.NONE) Badge(noteText(row.note), tone = noteTone(row.note), dot = true)
            Chevron()
        },
    )
}

/** How many lines the second line of a row may take: what the run is doing, and where it was seen. */
private const val ROW_LINES = 3

private fun SuggestionsState.countOf(group: SuggestionGroup): Int =
    when (group) {
        SuggestionGroup.NEW -> newCount
        SuggestionGroup.IN_PROGRESS -> inProgressCount
        SuggestionGroup.DONE -> doneCount
    }

internal fun groupLabel(group: SuggestionGroup): String =
    when (group) {
        SuggestionGroup.NEW -> "New"
        SuggestionGroup.IN_PROGRESS -> "In progress"
        SuggestionGroup.DONE -> "Done"
    }

private fun emptyText(group: SuggestionGroup): String =
    when (group) {
        SuggestionGroup.NEW -> "Nothing new"
        SuggestionGroup.IN_PROGRESS -> "Nothing in progress"
        SuggestionGroup.DONE -> "Nothing done yet"
    }

/** The tone of the badge of a note: a run in progress is information, a run that did not log it all is a warning. */
internal fun noteTone(note: RowNote): Tone = if (note == RowNote.WORKING) Tone.Info else Tone.Warning
