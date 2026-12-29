package cf.construct.mobile.feature.memory

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Avatar
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.Design
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.Tile
import cf.construct.mobile.core.designsystem.lucide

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

/** The lines of a card that tell a name and a value, such as the details of a thing. */
@Composable
internal fun KeyValues(rows: List<PageRow>) {
    Column(
        Modifier.padding(start = Spacing.L.dp, end = Spacing.L.dp, bottom = MemoryGaps.parts + MemoryGaps.details),
    ) {
        rows.forEachIndexed { index, row ->
            if (index > 0) Hairline(0.dp)
            Row(
                Modifier.fillMaxWidth().padding(vertical = MemoryGaps.cards),
                horizontalArrangement = Arrangement.spacedBy(Spacing.L.dp),
            ) {
                Text(
                    row.label,
                    Modifier.widthIn(max = LABEL_MAX).alignByBaseline(),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MemoryType.detail,
                )
                val ticket = isTicket(row.value)
                Text(
                    row.value,
                    Modifier.weight(1f).alignByBaseline(),
                    color =
                        if (ticket) {
                            LocalDesignColors.current.primaryText
                        } else {
                            MaterialTheme.colorScheme.onBackground
                        },
                    style = if (ticket) MemoryType.ticket else MemoryType.detailValue,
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
    CardSurface(modifier.testTag("thing-metric")) {
        Column(
            Modifier.padding(horizontal = MemoryGaps.card, vertical = Spacing.M.dp),
            verticalArrangement = Arrangement.spacedBy(MemoryGaps.lines),
        ) {
            MetaText(metric.label)
            Text(metric.value, color = MaterialTheme.colorScheme.onBackground, style = MemoryType.metric)
            if (metric.note.isNotEmpty()) MetaText(metric.note)
        }
    }
}

/** A row of a card: a [lead], the [title] with the [kind] of the thing after it, a quiet line and an end. */
@Composable
internal fun PageRowLine(
    title: String,
    modifier: Modifier = Modifier,
    kind: String? = null,
    sub: String = "",
    lead: (@Composable () -> Unit)? = null,
    onClick: (() -> Unit)? = null,
    trail: @Composable RowScope.() -> Unit = {},
) {
    val tap = if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier
    Row(
        modifier
            .fillMaxWidth()
            .then(tap)
            .heightIn(min = Design.rowMin)
            .padding(horizontal = Spacing.L.dp, vertical = MemoryGaps.row),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
    ) {
        lead?.invoke()
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(MemoryGaps.lines)) {
            // The kind stays beside a short name and goes under a long one.
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(Spacing.XS.dp),
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                Text(title, color = MaterialTheme.colorScheme.onBackground, style = MemoryType.name)
                if (kind != null) Badge(kind, compact = true)
            }
            if (sub.isNotEmpty()) {
                Text(
                    sub,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MemoryType.meta,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        trail()
    }
}

/** The quiet text at the end of a row, such as a count or a time. */
@Composable
internal fun RowEnd(text: String) {
    Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MemoryType.detail)
}

/** The faint chevron at the end of a row that opens a page. */
@Composable
internal fun RowChevron() {
    Icon(
        chevron,
        contentDescription = null,
        Modifier.size(18.dp).alpha(CHEVRON_ALPHA),
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

private val chevron = lucide("chevron-right", "m9 18 6-6-6-6")
private const val CHEVRON_ALPHA = 0.55f

/** Ask Construct: a soft pill, as wide as its words. */
@Composable
internal fun AskButton(onClick: () -> Unit) {
    val design = LocalDesignColors.current
    Row(
        Modifier
            .height(Design.button)
            .clip(CircleShape)
            .background(design.primarySoft)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = Spacing.M.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
    ) {
        Icon(ThingIcons.ask, contentDescription = null, Modifier.size(18.dp), tint = design.primaryText)
        Text("Ask Construct", color = design.primaryText, style = MemoryType.detailValue)
    }
}
