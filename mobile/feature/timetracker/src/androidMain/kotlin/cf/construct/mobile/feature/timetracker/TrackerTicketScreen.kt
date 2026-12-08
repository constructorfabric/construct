package cf.construct.mobile.feature.timetracker

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Avatar
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.DesignAlert
import cf.construct.mobile.core.designsystem.DesignCard
import cf.construct.mobile.core.designsystem.DesignTopBar
import cf.construct.mobile.core.designsystem.EmptyState
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.RowDivider
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.TitledCard
import cf.construct.mobile.core.designsystem.Tone
import cf.construct.mobile.core.model.TrackerSpan

/** A ticket's page: its title, its fields, the time Construct tracked on it, its description and its comments. */
@Suppress("LongMethod")
@Composable
internal fun TicketScreen(
    ticket: TicketDetails,
    span: TrackerSpan,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val period = if (span == TrackerSpan.WEEK) "this week" else "today"
    Column(modifier.fillMaxSize()) {
        DesignTopBar(title = ticket.id, onBack = onBack)
        Column(
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Spacing.L.dp),
            verticalArrangement = Arrangement.spacedBy(Spacing.L.dp),
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
                Text(
                    "${ticket.id} · Created by ${ticket.reporter} ${ticket.created} · Updated ${ticket.updated}",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall,
                )
                Text(
                    ticket.title,
                    color = MaterialTheme.colorScheme.onBackground,
                    style = MaterialTheme.typography.headlineSmall,
                    fontWeight = FontWeight.Bold,
                )
                if (ticket.tags.isNotEmpty()) {
                    Row(horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
                        ticket.tags.forEach { Badge(it, tone = Tone.Outline) }
                    }
                }
            }
            DesignCard {
                val fields =
                    listOf(
                        "Project" to ticket.project,
                        "Priority" to ticket.priority,
                        "Type" to ticket.type,
                        "State" to ticket.state,
                        "Assignee" to ticket.assignee,
                        "Subsystem" to ticket.subsystem,
                        "Fix versions" to ticket.fixVersions,
                        "Estimation" to ticket.estimation,
                        "Spent time" to ticket.spent,
                    )
                fields.forEachIndexed { index, (name, value) ->
                    if (index > 0) RowDivider()
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = Spacing.L.dp, vertical = Spacing.M.dp),
                        horizontalArrangement = Arrangement.spacedBy(Spacing.L.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(name, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        Text(
                            value,
                            Modifier.weight(1f),
                            color = MaterialTheme.colorScheme.onSurface,
                            fontWeight = FontWeight.Medium,
                            textAlign = TextAlign.End,
                        )
                    }
                }
            }
            DesignAlert(
                "Construct tracked this ticket $period. Submitted from Construct: ${ticket.spent}.",
            )
            TitledCard("Description") {
                Text(
                    ticket.description.ifEmpty { "No description." },
                    Modifier.padding(horizontal = Spacing.L.dp, vertical = Spacing.M.dp),
                    color = MaterialTheme.colorScheme.onSurface,
                )
            }
            TitledCard(
                "Comments",
                action = { Badge(ticket.comments.size.toString(), tone = Tone.Outline) },
            ) {
                if (ticket.comments.isEmpty()) EmptyState(null, "No comments yet.")
                ticket.comments.forEachIndexed { index, comment ->
                    if (index > 0) RowDivider()
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = Spacing.L.dp, vertical = Spacing.M.dp),
                        horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
                    ) {
                        Avatar(comment.who.take(1), LocalDesignColors.current.catPurple, small = true)
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp)) {
                            Text(
                                "${comment.who} · ${comment.ago}",
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                style = MaterialTheme.typography.bodySmall,
                            )
                            Text(comment.text, color = MaterialTheme.colorScheme.onSurface)
                        }
                    }
                }
            }
        }
    }
}
