package cf.construct.mobile.feature.timetracker

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.ButtonTone
import cf.construct.mobile.core.designsystem.ColorDot
import cf.construct.mobile.core.designsystem.DesignButton
import cf.construct.mobile.core.designsystem.DesignIconButton
import cf.construct.mobile.core.designsystem.DesignIcons
import cf.construct.mobile.core.designsystem.EmptyState
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.RowDivider
import cf.construct.mobile.core.designsystem.Segmented
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.StackBar
import cf.construct.mobile.core.designsystem.TitledCard
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask

private enum class TrackerView { MINE, PLAN }

/**
 * Shows [state] and loads nothing: the computer's Time tracker as the copy on the phone holds it, in one column, as
 * cards. It is read-only. The phone counts nothing, so a day or a week the computer sent nothing for says so and shows
 * no zeros. [extras] holds what no copy holds yet (the plan, the details of a ticket, the time per app): without it
 * those parts are not there.
 */
@Composable
fun TimeTrackerScreen(
    state: TimeTrackerState,
    actions: TimeTrackerActions,
    modifier: Modifier = Modifier,
    extras: TrackerExtras? = null,
) {
    var ticket by rememberSaveable { mutableStateOf<String?>(null) }
    val details = ticket?.let { extras?.tickets?.get(it) }
    if (details != null) {
        BackHandler { ticket = null }
        TicketScreen(details, state.span, onBack = { ticket = null }, modifier = modifier)
        return
    }
    when {
        state.loading && !state.hasCopy && state.failure == null -> {
            Box(modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
        }

        state.isEmpty -> {
            TrackerEmpty(modifier)
        }

        else -> {
            var view by rememberSaveable { mutableStateOf(TrackerView.MINE) }
            val plan = extras?.plan
            Column(
                modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Spacing.L.dp),
                verticalArrangement = Arrangement.spacedBy(Spacing.L.dp),
            ) {
                if (plan != null) {
                    Segmented(listOf(TrackerView.MINE to "My tracker", TrackerView.PLAN to "Plan"), view, { view = it })
                }
                if (plan != null && view == TrackerView.PLAN) {
                    PlanBody(plan)
                } else {
                    state.failure?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                    TrackerHeader(state, actions)
                    if (state.notSent) {
                        TrackerEmpty(
                            Modifier.testTag("tracker-not-sent"),
                            title = null,
                            text = TrackerText.notSent(state.span),
                        )
                    } else if (state.sent) {
                        TrackerNumbers(state, actions, extras) { ticket = it }
                    }
                }
            }
        }
    }
}

/** What the page says when the copy holds nothing from a computer: before the first copy, after "Delete everything". */
@Composable
private fun TrackerEmpty(
    modifier: Modifier,
    title: String? = TrackerText.EMPTY_TITLE,
    text: String? = TrackerText.EMPTY_TEXT,
) {
    EmptyState(title, text, modifier.testTag("tracker-empty"))
}

/** The time of the last update, and the controls that move the page: day or week, back, forward, a date. */
@Composable
private fun TrackerHeader(
    state: TimeTrackerState,
    actions: TimeTrackerActions,
) {
    val dates = TrackerDates()
    var picking by remember { mutableStateOf(false) }
    val weeks = state.span == TrackerSpan.WEEK
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.M.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            DesignIconButton(
                DesignIcons.chevronLeft,
                if (weeks) "Previous week" else "Previous day",
                actions.onPrevious,
                Modifier.testTag("tracker-previous"),
            )
            Column(
                Modifier.weight(1f).clickable { picking = true }.testTag("tracker-date"),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(
                    state.first?.let { first -> state.last?.let { last -> dates.range(first, last) } }.orEmpty(),
                    color = MaterialTheme.colorScheme.onBackground,
                    style = MaterialTheme.typography.bodyLarge,
                    fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold,
                )
                Text(
                    TrackerText.updated(state.updatedAt),
                    Modifier.testTag("tracker-updated"),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            DesignIconButton(
                DesignIcons.chevronRight,
                if (weeks) "Next week" else "Next day",
                actions.onNext,
                Modifier.testTag("tracker-next"),
                enabled = state.canGoNext,
            )
        }
        Segmented(
            listOf(TrackerSpan.DAY to "Day", TrackerSpan.WEEK to "Week"),
            state.span,
            actions.onSpan,
            Modifier.testTag("tracker-span"),
        )
        if (!state.onToday) {
            DesignButton(
                if (weeks) "This week" else "Today",
                actions.onToday,
                Modifier.testTag("tracker-today"),
                tone = ButtonTone.Tonal,
                small = true,
            )
        }
    }
    if (picking) {
        TrackerDatePicker(state, actions.onPick) { picking = false }
    }
}

/** The time spent, added up by project, activity type or ticket, and the tasks behind it. */
@Composable
private fun TrackerNumbers(
    state: TimeTrackerState,
    actions: TimeTrackerActions,
    extras: TrackerExtras?,
    onTicket: (String) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.L.dp)) {
        TitledCard(TrackerText.SPENT) {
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
            Row(
                Modifier.padding(horizontal = Spacing.L.dp, vertical = Spacing.XS.dp),
                verticalAlignment = Alignment.Bottom,
                horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
            ) {
                Text(
                    TrackerText.minutes(state.totalMinutes),
                    Modifier.testTag("tracker-total"),
                    color = MaterialTheme.colorScheme.onSurface,
                    style = MaterialTheme.typography.headlineMedium,
                    fontWeight = androidx.compose.ui.text.font.FontWeight.Bold,
                )
                Text(
                    "in total",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            val colors = state.spent.mapIndexed { index, row -> spentColor(row, index) }
            StackBar(
                state.spent.mapIndexed { index, row -> row.minutes.toFloat() to colors[index] },
                Modifier.padding(horizontal = Spacing.L.dp, vertical = Spacing.S.dp),
            )
            val links = LocalUriHandler.current
            // A ticket with a link opens in its tracker; the rest open their sessions.
            state.spent.forEachIndexed { index, row ->
                SpentRowView(row, state.by, colors[index]) {
                    if (row.ticketUrl.isEmpty()) actions.onOpenRow(row.name) else links.openUri(row.ticketUrl)
                }
            }
            Box(Modifier.padding(bottom = Spacing.S.dp))
        }
        TitledCard(TrackerText.TASKS) {
            TaskList(state.tasks, actions.onOpenTask, extras?.tickets?.keys.orEmpty(), onTicket)
            Box(Modifier.padding(bottom = Spacing.S.dp))
        }
        state.sessions?.let { SessionsDialog(it, actions.onCloseSessions) }
        if (state.activities.isNotEmpty()) ActivityList(state.activities)
        extras?.unread?.let { UnreadCard(it, state.span) }
    }
}

@Composable
private fun spentColor(
    row: SpentRow,
    index: Int,
): androidx.compose.ui.graphics.Color {
    val design = LocalDesignColors.current
    return if (row.name == TrackerText.NO_TICKET) design.other else design.chart[index % design.chart.size]
}

/**
 * The activities of the common list with time in the period, by group: each with its time, its occurrences and the
 * work behind it, marked for review when a task of it is unclear.
 */
@Composable
private fun ActivityList(groups: List<ActivityGroup>) {
    TitledCard(TrackerText.ACTIVITIES, Modifier.testTag("tracker-activities")) {
        groups.forEach { group ->
            Text(
                group.name,
                Modifier.padding(start = Spacing.L.dp, end = Spacing.L.dp, top = Spacing.M.dp),
                color = MaterialTheme.colorScheme.onSurface,
                style = MaterialTheme.typography.bodyMedium,
                fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold,
            )
            group.rows.forEach { row ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .padding(horizontal = Spacing.L.dp, vertical = Spacing.S.dp)
                        .testTag("tracker-activity-${row.name}"),
                    horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
                ) {
                    Column(Modifier.weight(1f)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
                            Text(row.name, color = MaterialTheme.colorScheme.onSurface)
                            if (row.review) {
                                cf.construct.mobile.core.designsystem.Badge(
                                    TrackerText.NEEDS_REVIEW,
                                    tone = cf.construct.mobile.core.designsystem.Tone.Warning,
                                )
                            }
                        }
                        Text(
                            (listOf(TrackerText.occurrences(row.occurrences)) + row.work).joinToString(" · "),
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    Text(TrackerText.minutes(row.minutes), color = MaterialTheme.colorScheme.onSurface)
                }
            }
        }
        Box(Modifier.padding(bottom = Spacing.S.dp))
    }
}

/** The tasks of the period: each with its project, activity type and ticket, and its time. Nothing can be changed. */
@Composable
private fun TaskList(
    tasks: List<TrackerTask>,
    open: (TrackerTask) -> Unit,
    detailed: Set<String>,
    onTicket: (String) -> Unit,
) {
    val links = LocalUriHandler.current
    if (tasks.isEmpty()) {
        EmptyState(null, TrackerText.NO_TASKS)
    }
    tasks.forEachIndexed { index, task ->
        if (index > 0) RowDivider()
        Row(
            Modifier
                .fillMaxWidth()
                .padding(
                    horizontal = Spacing.L.dp,
                    vertical = Spacing.M.dp,
                ).testTag("tracker-task-$index"),
            horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
        ) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp)) {
                Text(
                    task.name,
                    Modifier.clickable { open(task) }.testTag("tracker-task-open-$index"),
                    color = MaterialTheme.colorScheme.onSurface,
                    fontWeight = androidx.compose.ui.text.font.FontWeight.Medium,
                )
                Text(
                    if (task.ticketUrl.isEmpty() && task.ticket !in detailed) {
                        TrackerText.taskDetail(task)
                    } else {
                        "${task.project} · ${task.activity}"
                    },
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall,
                )
                // A ticket with a link opens in its tracker; one the page holds details of opens them.
                if (task.ticketUrl.isNotEmpty()) {
                    Text(
                        task.ticket,
                        Modifier.clickable { links.openUri(task.ticketUrl) }.testTag("tracker-ticket-$index"),
                        color = LocalDesignColors.current.primaryText,
                        style = MaterialTheme.typography.bodySmall,
                        fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold,
                    )
                } else if (task.ticket in detailed) {
                    Text(
                        task.ticket,
                        Modifier.clickable { onTicket(task.ticket) }.testTag("tracker-ticket-$index"),
                        color = LocalDesignColors.current.primaryText,
                        style = MaterialTheme.typography.bodySmall,
                        fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold,
                    )
                }
            }
            Text(
                TrackerText.minutes(task.minutes),
                color = MaterialTheme.colorScheme.onSurface,
                fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold,
            )
        }
    }
}

@Composable
private fun SpentRowView(
    row: SpentRow,
    by: SpentBy,
    color: androidx.compose.ui.graphics.Color,
    onClick: () -> Unit,
) {
    val tag = "tracker-spent-${by.name.lowercase()}-${row.name}"
    val spoken = "${row.name}, ${TrackerText.minutes(
        row.minutes,
    )}, ${row.percent} percent, ${TrackerText.tasks(row.tasks)}"
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(horizontal = Spacing.L.dp, vertical = Spacing.S.dp)
            .testTag(tag)
            .semantics(mergeDescendants = true) { contentDescription = spoken },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
    ) {
        ColorDot(color)
        Column(Modifier.weight(1f)) {
            Text(
                row.name,
                color = MaterialTheme.colorScheme.onSurface,
                fontWeight = androidx.compose.ui.text.font.FontWeight.Medium,
            )
            Text(
                "${row.percent}% · ${TrackerText.tasks(row.tasks)}" +
                    if (by == SpentBy.TICKET && row.project.isNotEmpty()) " · ${row.project}" else "",
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodySmall,
            )
        }
        Text(TrackerText.minutes(row.minutes), color = MaterialTheme.colorScheme.onSurface)
    }
}

/** The sessions behind a row or a task, as the computer's page lists them when one is opened. */
@Composable
private fun SessionsDialog(
    sessions: OpenSessions,
    close: () -> Unit,
) {
    val links = LocalUriHandler.current
    AlertDialog(
        onDismissRequest = close,
        confirmButton = {
            TextButton(
                onClick = close,
                Modifier.testTag("tracker-sessions-done"),
            ) { Text(TrackerText.DONE) }
        },
        title = { Text(sessions.title) },
        text = {
            Column(
                Modifier.verticalScroll(rememberScrollState()).testTag("tracker-sessions"),
                verticalArrangement = Arrangement.spacedBy(Spacing.M.dp),
            ) {
                if (sessions.ticketUrl.isNotEmpty()) {
                    Text(
                        TrackerText.OPEN_TICKET,
                        Modifier.clickable { links.openUri(sessions.ticketUrl) }.testTag("tracker-sessions-ticket"),
                        color = MaterialTheme.colorScheme.primary,
                    )
                }
                when {
                    !sessions.sent -> Text(TrackerText.SESSIONS_NOT_SENT)
                    sessions.lines.isEmpty() -> Text(TrackerText.NO_SESSIONS)
                }
                sessions.lines.forEachIndexed { index, line -> SessionLineView(index, line) }
            }
        },
    )
}

@Composable
private fun SessionLineView(
    index: Int,
    line: SessionLine,
) {
    val links = LocalUriHandler.current
    Column(Modifier.testTag("tracker-session-$index")) {
        Row(horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
            Text("${line.start} – ${line.end}", Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
            Text(TrackerText.minutes(line.minutes), style = MaterialTheme.typography.bodyLarge)
        }
        Text(
            "${line.tool} · ${line.project} · ${line.session}",
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyMedium,
        )
        Text(
            line.ticket,
            if (line.ticketUrl.isEmpty()) Modifier else Modifier.clickable { links.openUri(line.ticketUrl) },
            color =
                if (line.ticketUrl.isEmpty()) {
                    MaterialTheme.colorScheme.onSurfaceVariant
                } else {
                    MaterialTheme.colorScheme.primary
                },
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}
