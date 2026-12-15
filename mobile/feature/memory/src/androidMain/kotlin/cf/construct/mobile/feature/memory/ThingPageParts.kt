package cf.construct.mobile.feature.memory

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import cf.construct.mobile.core.designsystem.Avatar
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.DesignIcons
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.RowDivider
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.Tile
import cf.construct.mobile.core.designsystem.TitledCard
import cf.construct.mobile.core.designsystem.Tone

/** The colour of the lead of a thing: the same thing has the same colour on every page. */
@Composable
internal fun leadColor(mark: ThingMark): Color {
    val chart = LocalDesignColors.current.chart
    return chart[mark.shade % chart.size]
}

/** The round avatar of a person, or the tile of another kind of thing. */
@Composable
internal fun ThingLead(
    kind: String,
    mark: ThingMark,
    small: Boolean = false,
) {
    val color = leadColor(mark)
    if (kind == "person") {
        Avatar(mark.initials, color, small = small)
    } else {
        Tile(kindIcon(kind), color, small = small)
    }
}

/** The quiet icon before the title of a card of a thing's page. */
@Composable
internal fun CardIcon(icon: ImageVector) {
    Icon(icon, contentDescription = null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
}

/** One entry of a card: [main] text (crossed out when done) and a quiet line of [meta] parts under it. */
@Composable
internal fun Entry(
    main: String,
    meta: List<@Composable () -> Unit>,
    done: Boolean = false,
    extra: String? = null,
) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = Spacing.L.dp, vertical = Spacing.M.dp),
        horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
    ) {
        if (done) {
            Icon(
                DesignIcons.check,
                contentDescription = "Done",
                Modifier.size(18.dp),
                tint = LocalDesignColors.current.success,
            )
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(5.dp)) {
            Text(
                main,
                color = if (done) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
                textDecoration = if (done) TextDecoration.LineThrough else null,
            )
            if (extra != null) Text(extra, color = MaterialTheme.colorScheme.onSurface, fontSize = 13.sp)
            if (meta.isNotEmpty()) {
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
                    verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp),
                    itemVerticalAlignment = Alignment.CenterVertically,
                ) { meta.forEach { it() } }
            }
        }
    }
}

/** A quiet word of an entry's meta line. */
@Composable
internal fun MetaText(text: String) {
    Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
}

/** The due mark of an item as a badge: red when overdue, yellow when due soon, outlined otherwise. */
@Composable
internal fun DueBadge(
    text: String,
    tone: DueTone?,
    done: Boolean,
) {
    val badgeTone =
        when {
            done -> Tone.Outline
            tone == DueTone.OVERDUE -> Tone.Danger
            tone == DueTone.SOON -> Tone.Warning
            else -> Tone.Outline
        }
    Badge(text, tone = badgeTone)
}

/** The lines of a card that tell a name and a value, such as the details of a thing. */
@Composable
internal fun KeyValues(rows: List<PageRow>) {
    Column(Modifier.padding(horizontal = Spacing.L.dp)) {
        rows.forEachIndexed { index, row ->
            if (index > 0) RowDivider(0)
            Row(
                Modifier.fillMaxWidth().padding(vertical = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(Spacing.L.dp),
            ) {
                Text(row.label, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 14.sp)
                Text(
                    row.value,
                    Modifier.weight(1f),
                    color = MaterialTheme.colorScheme.onSurface,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                    textAlign = TextAlign.End,
                )
            }
        }
    }
}

/** One metric: its label, its value and its note, on a card of its own. */
@Composable
internal fun MetricCard(
    metric: PageMetric,
    modifier: Modifier = Modifier,
) {
    cf.construct.mobile.core.designsystem.DesignCard(modifier.testTag("thing-metric")) {
        Column(
            Modifier.padding(horizontal = 14.dp, vertical = Spacing.M.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            MetaText(metric.label)
            Text(
                metric.value,
                color = MaterialTheme.colorScheme.onSurface,
                fontSize = 22.sp,
                fontWeight = FontWeight.Bold,
            )
            if (metric.note.isNotEmpty()) MetaText(metric.note)
        }
    }
}

/** The decisions, which come first as in the design. */
internal fun LazyListScope.decisions(page: ThingPage) {
    if (page.decisions.isEmpty()) return
    item {
        TitledCard("Latest decisions", lead = { CardIcon(ThingIcons.decisions) }) {
            page.decisions.forEachIndexed { index, decision ->
                if (index > 0) RowDivider()
                Entry(decision.text, meta = listOf({ MetaText(shortDay(decision.date, page.todayYear)) }))
            }
        }
    }
}
