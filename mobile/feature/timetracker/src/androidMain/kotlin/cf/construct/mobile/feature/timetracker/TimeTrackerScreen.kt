package cf.construct.mobile.feature.timetracker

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
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask
import java.time.LocalDate
import java.time.ZoneOffset

/**
 * Shows [state] and loads nothing: the computer's Time tracker as the copy on the phone holds it, in one column. It is
 * read-only. The phone counts nothing, so a day or a week the computer sent nothing for says so and shows no zeros.
 */
@Composable
fun TimeTrackerScreen(
    state: TimeTrackerState,
    actions: TimeTrackerActions,
    modifier: Modifier = Modifier,
) {
    when {
        state.loading && !state.hasCopy && state.failure == null -> {
            Box(modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
        }

        state.isEmpty -> {
            TrackerEmpty(modifier)
        }

        else -> {
            Column(
                modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Spacing.L.dp),
                verticalArrangement = Arrangement.spacedBy(Spacing.L.dp),
            ) {
                state.failure?.let { Text(it, color = MaterialTheme.colorScheme.error) }
                TrackerHeader(state, actions)
                if (state.notSent) {
                    Text(
                        TrackerText.notSent(state.span),
                        Modifier.testTag("tracker-not-sent"),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        style = MaterialTheme.typography.bodyLarge,
                    )
                } else if (state.sent) {
                    TrackerNumbers(state, actions)
                }
            }
        }
    }
}

/** What the page says when the copy holds nothing from a computer: before the first copy, after "Delete everything". */
@Composable
private fun TrackerEmpty(modifier: Modifier) {
    Column(
        modifier.fillMaxSize().padding(horizontal = Spacing.XL.dp).testTag("tracker-empty"),
        verticalArrangement = Arrangement.spacedBy(Spacing.M.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(
            TrackerText.EMPTY_TITLE,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyLarge,
            fontWeight = FontWeight.SemiBold,
            textAlign = TextAlign.Center,
        )
        Text(
            TrackerText.EMPTY_TEXT,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyMedium,
            textAlign = TextAlign.Center,
        )
    }
}

/** The time of the last update, and the controls that move the page: day or week, back, forward, a date. */
@Composable
private fun TrackerHeader(
    state: TimeTrackerState,
    actions: TimeTrackerActions,
) {
    val dates = TrackerDates()
    var picking by remember { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.M.dp)) {
        Column(verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp)) {
            Text(
                TrackerText.TITLE,
                Modifier.semantics { heading() },
                color = MaterialTheme.colorScheme.onBackground,
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                TrackerText.updated(state.updatedAt),
                Modifier.testTag("tracker-updated"),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().testTag("tracker-span")) {
            val spans = listOf(TrackerSpan.DAY to "Day", TrackerSpan.WEEK to "Week")
            spans.forEachIndexed { index, (span, label) ->
                SegmentedButton(
                    selected = state.span == span,
                    onClick = { actions.onSpan(span) },
                    shape = SegmentedButtonDefaults.itemShape(index, spans.size),
                ) { Text(label) }
            }
        }
        TrackerSteps(state, actions, dates) { picking = true }
        if (!state.onToday) {
            TextButton(onClick = actions.onToday, modifier = Modifier.testTag("tracker-today")) {
                Text(if (state.span == TrackerSpan.WEEK) "This week" else "Today")
            }
        }
    }
    if (picking) {
        TrackerDatePicker(state, actions.onPick) { picking = false }
    }
}

/** Back, the dates the page stands on (a tap opens the calendar) and forward. */
@Composable
private fun TrackerSteps(
    state: TimeTrackerState,
    actions: TimeTrackerActions,
    dates: TrackerDates,
    onPickDate: () -> Unit,
) {
    val weeks = state.span == TrackerSpan.WEEK
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
    ) {
        TextButton(onClick = actions.onPrevious, modifier = Modifier.testTag("tracker-previous")) {
            Text(if (weeks) "Previous week" else "Previous day")
        }
        Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
            TextButton(onClick = onPickDate, modifier = Modifier.testTag("tracker-date")) {
                Text(
                    state.first?.let { first -> state.last?.let { last -> dates.range(first, last) } }.orEmpty(),
                    fontWeight = FontWeight.SemiBold,
                )
            }
        }
        TextButton(
            onClick = actions.onNext,
            enabled = state.canGoNext,
            modifier = Modifier.testTag("tracker-next"),
        ) { Text(if (weeks) "Next week" else "Next day") }
    }
}

/** The time spent, added up by project, activity type or ticket, and the tasks behind it. */
@Composable
private fun TrackerNumbers(
    state: TimeTrackerState,
    actions: TimeTrackerActions,
) {
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.M.dp)) {
        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.Bottom,
            horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
        ) {
            Text(
                TrackerText.SPENT,
                Modifier.weight(1f).semantics { heading() },
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                TrackerText.minutes(state.totalMinutes),
                Modifier.testTag("tracker-total"),
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
            )
        }
        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().testTag("tracker-by")) {
            val ways =
                listOf(SpentBy.PROJECT to "Projects", SpentBy.ACTIVITY to "Activity types", SpentBy.TICKET to "Tickets")
            ways.forEachIndexed { index, (by, label) ->
                SegmentedButton(
                    selected = state.by == by,
                    onClick = { actions.onBy(by) },
                    shape = SegmentedButtonDefaults.itemShape(index, ways.size),
                ) { Text(label, maxLines = 1) }
            }
        }
        state.spent.forEach { row -> SpentRowView(row, state.by) { actions.onOpenRow(row.name) } }
        HorizontalDivider()
        Text(
            TrackerText.TASKS,
            Modifier.semantics { heading() },
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
        )
        TaskList(state.tasks, actions.onOpenTask)
        state.sessions?.let { SessionsDialog(it, actions.onCloseSessions) }
        if (state.activities.isNotEmpty()) {
            HorizontalDivider()
            ActivityList(state.activities)
        }
    }
}

/**
 * The activities of the common list with time in the period, by group: each with its time, its occurrences and the
 * work behind it, marked for review when a task of it is unclear.
 */
@Composable
private fun ActivityList(groups: List<ActivityGroup>) {
    Column(Modifier.testTag("tracker-activities"), verticalArrangement = Arrangement.spacedBy(Spacing.M.dp)) {
        Text(
            TrackerText.ACTIVITIES,
            Modifier.semantics { heading() },
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
        )
        groups.forEach { group ->
            Text(group.name, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
            group.rows.forEach { row ->
                Row(
                    Modifier.fillMaxWidth().testTag("tracker-activity-${row.name}"),
                    horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
                ) {
                    Column(Modifier.weight(1f)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
                            Text(row.name, style = MaterialTheme.typography.bodyLarge)
                            if (row.review) {
                                Text(
                                    TrackerText.NEEDS_REVIEW,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    style = MaterialTheme.typography.bodyMedium,
                                )
                            }
                        }
                        Text(
                            (listOf(TrackerText.occurrences(row.occurrences)) + row.work).joinToString(" · "),
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                    Text(TrackerText.minutes(row.minutes), style = MaterialTheme.typography.bodyLarge)
                }
            }
        }
    }
}

/** The tasks of the period: each with its project, activity type and ticket, and its time. Nothing can be changed. */
@Composable
private fun TaskList(
    tasks: List<TrackerTask>,
    open: (TrackerTask) -> Unit,
) {
    val links = LocalUriHandler.current
    if (tasks.isEmpty()) {
        Text(TrackerText.NO_TASKS, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.M.dp)) {
        tasks.forEachIndexed { index, task ->
            Row(
                Modifier.fillMaxWidth().testTag("tracker-task-$index"),
                horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
            ) {
                Column(Modifier.weight(1f)) {
                    Text(
                        task.name,
                        Modifier.clickable { open(task) }.testTag("tracker-task-open-$index"),
                        style = MaterialTheme.typography.bodyLarge,
                    )
                    Text(
                        if (task.ticketUrl.isEmpty()) {
                            TrackerText.taskDetail(
                                task,
                            )
                        } else {
                            "${task.project} · ${task.activity}"
                        },
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    if (task.ticketUrl.isNotEmpty()) {
                        Text(
                            task.ticket,
                            Modifier.clickable { links.openUri(task.ticketUrl) }.testTag("tracker-ticket-$index"),
                            color = MaterialTheme.colorScheme.primary,
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                }
                Text(TrackerText.minutes(task.minutes), style = MaterialTheme.typography.bodyLarge)
            }
        }
    }
}

@Composable
private fun SpentRowView(
    row: SpentRow,
    by: SpentBy,
    onClick: () -> Unit,
) {
    val tag = "tracker-spent-${by.name.lowercase()}-${row.name}"
    val spoken = "${row.name}, ${TrackerText.minutes(
        row.minutes,
    )}, ${row.percent} percent, ${TrackerText.tasks(row.tasks)}"
    Column(
        Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .testTag(tag)
            .semantics(mergeDescendants = true) { contentDescription = spoken },
        verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
            Text(row.name, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
            Text(TrackerText.minutes(row.minutes), style = MaterialTheme.typography.bodyLarge)
        }
        LinearProgressIndicator(progress = { row.percent / PERCENT_FULL }, modifier = Modifier.fillMaxWidth())
        Text(
            "${row.percent}% · ${TrackerText.tasks(row.tasks)}" +
                if (by == SpentBy.TICKET && row.project.isNotEmpty()) " · ${row.project}" else "",
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}

private const val PERCENT_FULL = 100f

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
