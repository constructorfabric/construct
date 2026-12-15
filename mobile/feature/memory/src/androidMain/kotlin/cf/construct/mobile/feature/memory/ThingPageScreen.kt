package cf.construct.mobile.feature.memory

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.ButtonTone
import cf.construct.mobile.core.designsystem.Chevron
import cf.construct.mobile.core.designsystem.DesignButton
import cf.construct.mobile.core.designsystem.DesignRow
import cf.construct.mobile.core.designsystem.DesignTopBar
import cf.construct.mobile.core.designsystem.RowDivider
import cf.construct.mobile.core.designsystem.SectionLabel
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.TitledCard
import cf.construct.mobile.core.designsystem.Tone
import cf.construct.mobile.core.designsystem.TrailText

/**
 * The page of one thing, read-only: its summary and details, the latest decisions, the next actions, promises and
 * follow-ups with due marks (done ones crossed out), metrics, questions, the people who work on it, related things
 * and where it was learned. A linked thing calls [onOpen]; [onBack] goes back; Ask Construct calls [onAsk] with the
 * name of the thing.
 */
@Composable
fun ThingPageScreen(
    page: ThingPage,
    onOpen: (String) -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    onAsk: (String) -> Unit = {},
) {
    // Each page has a list state of its own: a page opened from another starts at its top. The stack keeps the
    // state of a page under another, so back to it shows it where the person left it.
    key(page.id) {
        Column(modifier.fillMaxSize()) {
            DesignTopBar(title = kindLabel(page.kind, page.space), onBack = onBack)
            LazyColumn(
                Modifier.fillMaxSize(),
                contentPadding = PaddingValues(Spacing.L.dp),
                verticalArrangement = Arrangement.spacedBy(Spacing.L.dp),
            ) {
                item { Hero(page, onAsk) }
                summary(page)
                tracked(page, onOpen)
                decisions(page)
                commitments(page)
                metricsAndQuestions(page)
                people(page, onOpen)
            }
        }
    }
}

@Composable
private fun Hero(
    page: ThingPage,
    onAsk: (String) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(Spacing.M.dp)) {
        HeroTop(page)
        DesignButton(
            "Ask Construct",
            { onAsk(page.name) },
            tone = ButtonTone.Tonal,
            small = true,
            icon = ThingIcons.ask,
        )
    }
}

/** The lead, the name, the status and when the thing last changed, and what the Time tracker counted. */
@Composable
private fun HeroTop(page: ThingPage) {
    Row(
        Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
    ) {
        ThingLead(page.kind, page.mark)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp)) {
            Text(
                page.name,
                color = MaterialTheme.colorScheme.onBackground,
                style = MaterialTheme.typography.headlineSmall,
            )
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
            ) {
                if (page.status.isNotEmpty()) {
                    Badge(page.status, tone = statusTone(page.status), dot = statusDot(page.status))
                }
                page.changed?.let { MetaText(agoText(it)) }
            }
            page.tracked?.let { MetaText("Time tracker: ${weeksText(it.weeks)}") }
        }
    }
}

private fun LazyListScope.summary(page: ThingPage) {
    if (page.summary.isEmpty() && page.rows.isEmpty()) return
    item {
        TitledCard("Summary", lead = { CardIcon(ThingIcons.summary) }) {
            if (page.summary.isNotEmpty()) {
                Text(
                    page.summary,
                    Modifier.padding(
                        start = Spacing.L.dp,
                        end = Spacing.L.dp,
                        top = Spacing.S.dp,
                        bottom = Spacing.M.dp,
                    ),
                    color = MaterialTheme.colorScheme.onSurface,
                )
            }
            if (page.rows.isNotEmpty()) {
                RowDivider(0)
                KeyValues(page.rows)
            }
        }
    }
}

/** What the Time tracker counted: its tasks, then the things it links to, each with its time. */
private fun LazyListScope.tracked(
    page: ThingPage,
    onOpen: (String) -> Unit,
) {
    val tracked = page.tracked ?: return
    if (tracked.trackerOnly) item(key = page.id + "note") { MetaText(TRACKER_ONLY_NOTE) }
    if (tracked.tasks.isNotEmpty()) {
        item(key = page.id + "tasks") {
            TitledCard("Tasks this week and last week") {
                FoldedRows(tracked.tasks, page.id + "tasks") { task -> DesignRow(task.name, sub = taskDetails(task)) }
            }
        }
    }
    tracked.linked.forEach { group ->
        item(key = page.id + "linked" + group.kind) {
            TitledCard(linkedTitle(group.kind)) {
                FoldedRows(group.links, page.id + "linked" + group.kind) { link ->
                    val id = link.id
                    DesignRow(
                        link.name,
                        trail = {
                            TrailText(trackerTime(link.minutes))
                            if (id != null) Chevron()
                        },
                        onClick = id?.let { { onOpen(it) } },
                    )
                }
            }
        }
    }
}

/** The first [TRACKED_SHOWN] rows of a list, and a row that shows the others, as the computer's page does. */
@Composable
private fun <T> FoldedRows(
    items: List<T>,
    key: String,
    row: @Composable (T) -> Unit,
) {
    var full by rememberSaveable(key) { mutableStateOf(false) }
    val hidden = items.size - TRACKED_SHOWN
    val shown = if (full || hidden <= 0) items else items.take(TRACKED_SHOWN)
    shown.forEachIndexed { index, item ->
        if (index > 0) RowDivider()
        row(item)
    }
    if (hidden > 0) {
        RowDivider()
        DesignRow(
            if (full) "Show less" else "Show full history ($hidden more)",
            titleColor = MaterialTheme.colorScheme.primary,
            onClick = { full = !full },
        )
    }
}

/** The next actions, the promises and the follow-ups. */
private fun LazyListScope.commitments(page: ThingPage) {
    commitmentCard("Next actions", ThingIcons.actions, page.actions, page.todayYear, key = page.id + "actions")
    commitmentCard("Promises", ThingIcons.promises, page.promises, page.todayYear, key = page.id + "promises")
    commitmentCard("Follow-ups", ThingIcons.followUps, page.followUps, page.todayYear, key = page.id + "followups")
}

private fun LazyListScope.commitmentCard(
    title: String,
    icon: ImageVector,
    items: List<PageCommitment>,
    todayYear: Int,
    key: String,
) {
    if (items.isEmpty()) return
    item(key = key) {
        var full by rememberSaveable(key) { mutableStateOf(false) }
        // The open ones first, then the latest done ones; the rest behind "Show full history".
        var open = 0
        var done = 0
        val shown = if (full) items else items.filter { if (it.done) done++ < DONE_SHOWN else open++ < OPEN_SHOWN }
        val hidden = items.size - shown.size
        TitledCard(title, lead = { CardIcon(icon) }) {
            shown.forEachIndexed { index, item ->
                if (index > 0) RowDivider()
                val mark = commitmentMark(item, todayYear)
                Entry(
                    main = item.text,
                    done = item.done,
                    meta = listOfNotNull(mark?.let { { DueBadge(it, item.tone, item.done) } }),
                )
            }
            if (hidden > 0 || full) {
                RowDivider()
                DesignRow(
                    if (full) "Show less" else "Show full history ($hidden more)",
                    titleColor = MaterialTheme.colorScheme.primary,
                    onClick = { full = !full },
                )
            }
        }
    }
}

/** The decisions, which come first as in the design. */
private fun LazyListScope.decisions(page: ThingPage) {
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

/** The metrics, under a label of their own, and the questions. */
private fun LazyListScope.metricsAndQuestions(page: ThingPage) {
    if (page.metrics.isNotEmpty()) {
        item {
            Column(verticalArrangement = Arrangement.spacedBy(Spacing.M.dp)) {
                SectionLabel("Metrics")
                page.metrics.chunked(2).forEach { pair ->
                    // The two of a row are as tall as the taller, as on the computer.
                    Row(
                        Modifier.fillMaxWidth().height(IntrinsicSize.Min),
                        horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
                    ) {
                        pair.forEach { MetricCard(it, Modifier.weight(1f).fillMaxHeight()) }
                        if (pair.size == 1) Column(Modifier.weight(1f)) {}
                    }
                }
            }
        }
    }
    if (page.questions.isNotEmpty()) {
        item {
            TitledCard("Open questions", lead = { CardIcon(ThingIcons.questions) }) {
                page.questions.forEachIndexed { index, question ->
                    if (index > 0) RowDivider()
                    Entry(
                        main = question.text,
                        done = question.answer.isNotEmpty(),
                        extra = question.answer.takeIf { it.isNotEmpty() }?.let { "Answered: $it" },
                        meta = listOf({ MetaText("asked ${shortDay(question.askedAt, page.todayYear)}") }),
                    )
                }
            }
        }
    }
}

/** The people, the related things and where it was learned. */
private fun LazyListScope.people(
    page: ThingPage,
    onOpen: (String) -> Unit,
) {
    if (page.working.isNotEmpty()) {
        item {
            TitledCard(
                "Who is working on what",
                lead = { CardIcon(ThingIcons.people) },
                action = { Badge("Now", tone = Tone.Success, dot = true) },
            ) {
                page.working.forEachIndexed { index, person ->
                    if (index > 0) RowDivider()
                    DesignRow(
                        person.name,
                        sub = person.what.takeIf { it.isNotEmpty() },
                        lead = { ThingLead("person", person.mark, small = true) },
                        trail = { Chevron() },
                        onClick = { onOpen(person.id) },
                    )
                }
            }
        }
    }
    if (page.related.isNotEmpty()) {
        item {
            TitledCard("Related", lead = { CardIcon(ThingIcons.related) }) {
                page.related.forEachIndexed { index, related ->
                    if (index > 0) RowDivider()
                    DesignRow(
                        related.name,
                        sub = related.line.takeIf { it.isNotEmpty() },
                        lead = { ThingLead(related.kind, related.mark, small = true) },
                        trail = {
                            Badge(kindLabel(related.kind, related.space), tone = Tone.Neutral)
                            Chevron()
                        },
                        modifier = Modifier.clickable { onOpen(related.id) },
                    )
                }
            }
        }
    }
    if (page.learnedFrom.isNotEmpty()) {
        item {
            TitledCard("Learned from", lead = { CardIcon(ThingIcons.learned) }) {
                page.learnedFrom.forEachIndexed { index, learned ->
                    if (index > 0) RowDivider()
                    DesignRow(
                        learned.tool,
                        lead = { ToolLead(learned.tool) },
                        trail = { TrailText(learnedCount(learned)) },
                    )
                }
            }
        }
    }
}
