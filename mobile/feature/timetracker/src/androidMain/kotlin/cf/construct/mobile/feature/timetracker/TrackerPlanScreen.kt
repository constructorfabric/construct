package cf.construct.mobile.feature.timetracker

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.DesignIcons
import cf.construct.mobile.core.designsystem.DesignRow
import cf.construct.mobile.core.designsystem.EmptyState
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.ProgressLine
import cf.construct.mobile.core.designsystem.RowDivider
import cf.construct.mobile.core.designsystem.Segmented
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.Tile
import cf.construct.mobile.core.designsystem.TitledCard
import cf.construct.mobile.core.designsystem.Tone
import cf.construct.mobile.core.designsystem.TrailText

private enum class PlanSpan { DAY, WEEK }

/**
 * The Plan: the goals of the day or the week with how far each is, and the tasks in the four places of the matrix.
 * Read-only: the phone shows the plan, the computer keeps it.
 */
@Composable
internal fun PlanBody(plan: PlanState) {
    var span by rememberSaveable { mutableStateOf(PlanSpan.DAY) }
    val day = span == PlanSpan.DAY
    val goals = if (day) plan.dayGoals else plan.weekGoals
    val tasks = if (day) plan.dayTasks else plan.weekTasks
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.L.dp)) {
        Segmented(listOf(PlanSpan.DAY to "Day", PlanSpan.WEEK to "Week"), span, { span = it })
        TitledCard(
            if (day) "Goals for today" else "Goals for this week",
            lead = { Tile(DesignIcons.check, LocalDesignColors.current.catBlue, small = true) },
        ) {
            if (goals.isEmpty()) EmptyState(null, if (day) "No goals for today yet." else "No goals for this week yet.")
            goals.forEachIndexed { index, goal ->
                if (index > 0) RowDivider()
                Column(
                    Modifier.fillMaxWidth().padding(horizontal = Spacing.L.dp, vertical = Spacing.M.dp),
                    verticalArrangement = Arrangement.spacedBy(Spacing.S.dp),
                ) {
                    Row(horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp)) {
                        Text(goal.text, Modifier.weight(1f), color = MaterialTheme.colorScheme.onSurface)
                        Text(
                            "${goal.percent}%",
                            color = MaterialTheme.colorScheme.onSurface,
                            fontWeight = FontWeight.SemiBold,
                        )
                    }
                    ProgressLine(goal.percent / PERCENT_FULL, color = LocalDesignColors.current.catTeal)
                }
            }
        }
        Text(
            if (day) "Today's priorities" else "This week's priorities",
            Modifier.padding(horizontal = Spacing.XS.dp),
            color = MaterialTheme.colorScheme.onBackground,
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
        )
        Quadrant.entries.forEach { quadrant -> QuadrantCard(quadrant, tasks.filter { it.quadrant == quadrant }) }
    }
}

private const val PERCENT_FULL = 100f

@Suppress("LongMethod")
@Composable
private fun QuadrantCard(
    quadrant: Quadrant,
    tasks: List<PlanTask>,
) {
    val colors = LocalDesignColors.current
    val tint =
        when (quadrant) {
            Quadrant.DO -> colors.catBrown
            Quadrant.SCHEDULE -> colors.catBlue
            Quadrant.DELEGATE -> colors.catTeal
            Quadrant.DROP -> colors.catPurple
        }
    TitledCard(
        PlanText.title(quadrant),
        lead = { Tile(DesignIcons.check, tint, small = true) },
        action = {
            Badge(
                tasks.count { !it.done }.toString(),
                tone =
                    if (quadrant ==
                        Quadrant.DO
                    ) {
                        Tone.Danger
                    } else {
                        Tone.Outline
                    },
                dot = true,
            )
        },
    ) {
        Text(
            PlanText.hint(quadrant),
            Modifier.padding(start = Spacing.L.dp, end = Spacing.L.dp, top = Spacing.XS.dp, bottom = Spacing.XS.dp),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodySmall,
        )
        if (tasks.isEmpty()) {
            Text(
                "Nothing here",
                Modifier.padding(start = Spacing.L.dp, end = Spacing.L.dp, bottom = Spacing.M.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
        tasks.forEachIndexed { index, task ->
            if (index > 0) RowDivider()
            DesignRow(
                task.title,
                sub = task.whenText,
                titleColor =
                    if (task.done) {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    } else {
                        MaterialTheme.colorScheme.onSurface
                    },
                trail = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        TrailText(if (task.done) "Done" else task.project)
                    }
                },
            )
        }
    }
}
