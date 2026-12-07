package cf.construct.mobile.feature.timetracker

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.ColorDot
import cf.construct.mobile.core.designsystem.Design
import cf.construct.mobile.core.designsystem.DesignRow
import cf.construct.mobile.core.designsystem.EmptyState
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.RowDivider
import cf.construct.mobile.core.designsystem.Segmented
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.StackBar
import cf.construct.mobile.core.designsystem.Tile
import cf.construct.mobile.core.designsystem.TitledCard
import cf.construct.mobile.core.designsystem.TrailText

/** The total of the period, split by project, activity type or ticket as a bar and a legend of rows. */
@Composable
internal fun SpentCard(
    state: TimeTrackerState,
    actions: TimeTrackerActions,
) {
    val name = TrackerPeriodText.periodName(state.age, state.span)
    TitledCard(
        TrackerText.SPENT,
        lead = { Tile(TrackerIcons.clock, LocalDesignColors.current.catBlue, small = true) },
    ) {
        Segmented(
            listOf(
                SpentBy.PROJECT to "Projects",
                SpentBy.ACTIVITY to "Activity types",
                SpentBy.TICKET to "Tickets",
            ),
            state.by,
            actions.onBy,
            Modifier.padding(horizontal = Spacing.L.dp, vertical = Spacing.S.dp).testTag("tracker-by"),
        )
        if (state.totalMinutes == 0) {
            EmptyState(null, TrackerPeriodText.noTime(name))
        } else {
            Row(
                Modifier.padding(start = Spacing.L.dp, end = Spacing.L.dp, top = Spacing.XS.dp, bottom = Spacing.M.dp),
                verticalAlignment = Alignment.Bottom,
                horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
            ) {
                Text(
                    TrackerText.minutes(state.totalMinutes),
                    Modifier.testTag("tracker-total"),
                    color = MaterialTheme.colorScheme.onSurface,
                    fontSize = Design.display,
                    fontWeight = FontWeight.Bold,
                )
                Text(
                    TrackerPeriodText.inTotal(name),
                    Modifier.padding(bottom = Spacing.XS.dp),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            val colors = state.spent.mapIndexed { index, row -> spentColor(row, index) }
            StackBar(
                state.spent.mapIndexed { index, row -> row.minutes.toFloat() to colors[index] },
                Modifier.padding(horizontal = Spacing.L.dp, vertical = Spacing.S.dp),
            )
            val links = LocalUriHandler.current
            // The divider of a row begins after its dot, as the design has it.
            val legendInset = Spacing.L.dp + Design.dot + Spacing.M.dp
            // A ticket with a link opens in its tracker; the rest open their sessions.
            state.spent.forEachIndexed { index, row ->
                if (index > 0) RowDivider(legendInset)
                SpentRowView(row, state.by, colors[index]) {
                    if (row.ticketUrl.isEmpty()) actions.onOpenRow(row.name) else links.openUri(row.ticketUrl)
                }
            }
            Box(Modifier.padding(bottom = Spacing.S.dp))
        }
    }
}

@Composable
private fun spentColor(
    row: SpentRow,
    index: Int,
): Color {
    val design = LocalDesignColors.current
    return if (row.name == TrackerText.NO_TICKET) design.other else design.chart[index % design.chart.size]
}

/** A row of the time spent: a dot in its colour on the bar, its name, its tasks or project, and its time and share. */
@Composable
private fun SpentRowView(
    row: SpentRow,
    by: SpentBy,
    color: Color,
    onClick: () -> Unit,
) {
    val tag = "tracker-spent-${by.name.lowercase()}-${row.name}"
    val spoken = "${row.name}, ${TrackerText.minutes(
        row.minutes,
    )}, ${row.percent} percent, ${TrackerText.tasks(row.tasks)}"
    DesignRow(
        row.name,
        Modifier.testTag(tag).semantics(mergeDescendants = true) { contentDescription = spoken },
        // A ticket names its project under it; the others count their tasks.
        sub = if (by == SpentBy.TICKET && row.project.isNotEmpty()) row.project else TrackerText.tasks(row.tasks),
        lead = { ColorDot(color) },
        trail = { TrailText("${TrackerText.minutes(row.minutes)} · ${row.percent}%") },
        onClick = onClick,
    )
}
