package cf.construct.mobile.feature.memory

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.Chevron
import cf.construct.mobile.core.designsystem.Design
import cf.construct.mobile.core.designsystem.DesignCard
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.Tone

/** The tone of a status badge: running things green, paused ones grey, abandoned ones yellow. */
internal fun statusTone(status: String): Tone =
    when (status) {
        "Active", "Live", "Beta" -> Tone.Success
        "In development", "Pilot" -> Tone.Info
        "Abandoned" -> Tone.Warning
        else -> Tone.Neutral
    }

/** One thing of the list as a card: name and last change, summary, the time it took, status, and the next open item. */
@Composable
internal fun ThingCard(
    row: MemoryRow,
    onOpen: (String) -> Unit,
) {
    DesignCard {
        Row(
            Modifier.fillMaxWidth().clickable { onOpen(row.id) }.padding(Spacing.L.dp),
            horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
        ) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
                    Text(
                        row.name,
                        Modifier.weight(1f),
                        color = MaterialTheme.colorScheme.onSurface,
                        fontWeight = FontWeight.Medium,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    row.changed?.let {
                        Text(agoText(it), color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 12.5.sp)
                    }
                    if (row.trackerOnly) Badge("Time tracker", tone = Tone.Outline)
                }
                if (row.summary.isNotEmpty()) {
                    Text(
                        row.summary,
                        color = MaterialTheme.colorScheme.onSurface,
                        fontSize = 13.sp,
                        maxLines = 3,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                TrackedLines(row)
                if (row.status.isNotEmpty()) Badge(row.status, tone = statusTone(row.status), dot = true)
                row.next?.let { next -> NextBox(next) }
            }
            Chevron()
        }
    }
}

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
        Text(label, color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 11.sp)
        Text(
            value,
            color = MaterialTheme.colorScheme.onSurface,
            fontSize = 13.sp,
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun NextBox(next: MemoryNext) {
    val shape = RoundedCornerShape(Design.radiusSmall)
    Column(
        Modifier
            .fillMaxWidth()
            .border(BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant), shape)
            .padding(horizontal = Spacing.M.dp, vertical = 7.dp),
    ) {
        Text("Next", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 11.sp)
        Text(
            nextText(next),
            color =
                if (next.tone == DueTone.OVERDUE) {
                    MaterialTheme.colorScheme.error
                } else {
                    MaterialTheme.colorScheme.onSurface
                },
            fontSize = 14.sp,
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
        )
    }
}
