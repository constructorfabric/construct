package cf.construct.mobile.feature.memory

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Avatar
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.Design
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.Tone

/** The tone of a status badge, as in the design: running things green, new blue, paused yellow, others grey. */
internal fun statusTone(status: String): Tone =
    when (status) {
        "Active", "Live", "Beta" -> Tone.Success
        "In development", "Pilot" -> Tone.Info
        "Paused" -> Tone.Warning
        else -> Tone.Neutral
    }

/** Whether a status badge has a dot: only a coloured one, as in the design. */
internal fun statusDot(status: String): Boolean = statusTone(status) != Tone.Neutral

/** An abandoned thing is a little fainter than the others. */
private const val ABANDONED_ALPHA = 0.85f

/**
 * One thing of the list as a card, top to bottom: its name and when it last changed; its status; the last step
 * finished on it, or two lines of its profile; what the Time tracker counted for it; and the people who work on it.
 */
@Composable
internal fun ThingCard(
    row: MemoryRow,
    onOpen: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val abandoned = row.status == "Abandoned"
    CardSurface(modifier.alpha(if (abandoned) ABANDONED_ALPHA else 1f)) {
        Column(
            Modifier
                .fillMaxWidth()
                .clickable { onOpen(row.id) }
                .padding(horizontal = Spacing.L.dp, vertical = MemoryGaps.card),
            verticalArrangement = Arrangement.spacedBy(MemoryGaps.parts),
        ) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
                Text(
                    row.name,
                    Modifier.weight(1f).alignByBaseline(),
                    color =
                        if (abandoned) {
                            MaterialTheme.colorScheme.onSurfaceVariant
                        } else {
                            MaterialTheme.colorScheme.onBackground
                        },
                    style = MemoryType.name,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                row.changed?.let {
                    Text(
                        agoText(it),
                        Modifier.alignByBaseline(),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        style = MemoryType.age,
                    )
                }
            }
            if (row.status.isNotEmpty() || row.trackerOnly) {
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
                    verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp),
                ) {
                    if (row.status.isNotEmpty()) {
                        Badge(row.status, tone = statusTone(row.status), dot = statusDot(row.status), compact = true)
                    }
                    if (row.trackerOnly) Badge("Time tracker", tone = Tone.Outline, compact = true)
                }
            }
            row.lastWorked?.let { LastWorked(it) }
            KeyFacts(row.keyFacts)
            TrackedLines(row)
            Foot(row)
        }
    }
}

/** The foot of a card: the people who work on the thing, and at its end the tools that taught it. */
@Composable
private fun Foot(row: MemoryRow) {
    if (row.people.isEmpty() && row.tools.isEmpty()) return
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        People(row)
        Spacer(Modifier.weight(1f))
        ToolMarks(row.tools)
    }
}

/** The last step finished on a thing, in a box of its own. */
@Composable
private fun LastWorked(text: String) {
    val scheme = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(Design.radiusSmall)
    // The box is the page's own colour on a light card and the second surface on a dark one, as in the design.
    val back = if (inDarkTheme()) LocalDesignColors.current.surface2 else scheme.background
    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(back)
            .border(BorderStroke(1.dp, scheme.outlineVariant), shape)
            .padding(horizontal = 10.dp, vertical = 7.dp),
        verticalArrangement = Arrangement.spacedBy(1.dp),
    ) {
        Text(
            "Last worked on",
            color = scheme.onSurfaceVariant,
            style = MemoryType.micro,
        )
        Text(
            text,
            color = scheme.onBackground,
            style = MemoryType.step,
        )
    }
}

/** Up to two lines of a thing's profile: the name of each on the left, its text on the right. */
@Composable
private fun KeyFacts(facts: List<PageRow>) {
    if (facts.isEmpty()) return
    Column(Modifier.padding(vertical = MemoryGaps.details)) {
        facts.forEachIndexed { index, fact ->
            if (index > 0) Hairline(0.dp)
            Row(
                Modifier.fillMaxWidth().padding(vertical = Spacing.XS.dp),
                horizontalArrangement = Arrangement.spacedBy(Spacing.L.dp),
            ) {
                Text(
                    fact.label,
                    Modifier.widthIn(max = LABEL_MAX),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MemoryType.meta,
                )
                Text(
                    fact.value,
                    Modifier.weight(1f),
                    color = MaterialTheme.colorScheme.onBackground,
                    style = MemoryType.fact,
                    textAlign = TextAlign.End,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/** The widest the name of a line of details gets, so its value always has room. */
internal val LABEL_MAX = 160.dp

/** The people who work on a thing: round marks that overlap, and how many more there are. */
@Composable
private fun People(row: MemoryRow) {
    if (row.people.isEmpty()) return
    val chart = LocalDesignColors.current.chart
    val ring = MaterialTheme.colorScheme.surface
    val names = row.people.joinToString { it.name }
    Row(
        Modifier.offset(x = (-RING).dp).semantics { contentDescription = "People: $names" },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy((-OVERLAP).dp)) {
            row.people.forEach { person ->
                // A ring of the card's colour round each mark, so that where they overlap each one is seen.
                Box(Modifier.clip(CircleShape).background(ring).padding(RING.dp)) {
                    Avatar(person.initials, chart[person.shade % chart.size], small = true)
                }
            }
        }
        if (row.morePeople > 0) {
            Text(
                "+${row.morePeople}",
                Modifier.padding(start = MemoryGaps.parts - RING.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MemoryType.more,
            )
        }
    }
}

private const val RING = 2
private const val OVERLAP = 10

/** What the Time tracker counted for the thing: the time of each week and, for its own things, tasks and links. */
@Composable
private fun TrackedLines(row: MemoryRow) {
    row.weeks?.let { CardLine("Time", weeksText(it)) }
    row.peek?.let { peek ->
        if (peek.tasks.isNotEmpty()) CardLine("Tasks", peekText(peek.tasks, peek.moreTasks))
        peek.linked.forEach { CardLine(linkedTitle(it.kind), peekText(it.links.map(::linkText), it.more)) }
    }
}

/** A quiet label with its value under it, kept to the width of the card. */
@Composable
private fun CardLine(
    label: String,
    value: String,
) {
    Column {
        Text(label, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MemoryType.micro)
        Text(
            value,
            color = MaterialTheme.colorScheme.onBackground,
            style = MemoryType.meta,
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
