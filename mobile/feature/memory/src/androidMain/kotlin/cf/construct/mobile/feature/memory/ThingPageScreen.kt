package cf.construct.mobile.feature.memory

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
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
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.Design
import cf.construct.mobile.core.designsystem.DesignIconButton
import cf.construct.mobile.core.designsystem.DesignTopBar
import cf.construct.mobile.core.designsystem.Spacing

/**
 * The page of one thing, read-only: its summary and details, the latest decisions, the next actions, promises and
 * follow-ups with due marks (done ones crossed out), metrics, questions, the people who work on it, related things
 * and where it was learned. A linked thing calls [onOpen]; [onBack] goes back; Ask Construct, on the page and in its
 * menu, calls [onAsk] with the name of the thing; [onOpenSettings] opens what the tools may read.
 */
@Composable
fun ThingPageScreen(
    page: ThingPage,
    onOpen: (String) -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    onAsk: (String) -> Unit = {},
    onOpenSettings: () -> Unit = {},
) {
    // Each page has a list state of its own: a page opened from another starts at its top. The stack keeps the
    // state of a page under another, so back to it shows it where the person left it.
    key(page.id) {
        var menu by rememberSaveable { mutableStateOf(false) }
        Column(modifier.fillMaxSize()) {
            DesignTopBar(title = kindLabel(page.kind, page.space), onBack = onBack) {
                DesignIconButton(ThingIcons.more, "More", { menu = true })
            }
            LazyColumn(
                Modifier.fillMaxSize(),
                contentPadding =
                    PaddingValues(
                        start = Spacing.L.dp,
                        end = Spacing.L.dp,
                        top = Spacing.S.dp,
                        bottom = Spacing.XL.dp,
                    ),
                verticalArrangement = Arrangement.spacedBy(Spacing.L.dp),
            ) {
                item { Hero(page, onAsk) }
                summary(page)
                tracked(page, onOpen)
                decisions(page, onOpen)
                commitments(page, onOpen)
                metrics(page)
                questions(page, onOpen)
                working(page, onOpen)
                related(page, onOpen)
                learnedFrom(page, onOpenSettings)
            }
        }
        if (menu) ThingMenu(page.name, onAsk = { onAsk(page.name) }, onClose = { menu = false })
    }
}

@Composable
private fun Hero(
    page: ThingPage,
    onAsk: (String) -> Unit,
) {
    Column(Modifier.padding(top = Spacing.XS.dp), verticalArrangement = Arrangement.spacedBy(MemoryGaps.cards)) {
        HeroTop(page)
        AskButton { onAsk(page.name) }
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
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(MemoryGaps.lines)) {
            Text(
                page.name,
                Modifier.semantics { heading() },
                color = MaterialTheme.colorScheme.onBackground,
                style = MemoryType.hero,
            )
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
                verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp),
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                if (page.status.isNotEmpty()) {
                    Badge(page.status, tone = statusTone(page.status), dot = statusDot(page.status), compact = true)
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
        PageCard("Summary", ThingIcons.summary) {
            if (page.summary.isNotEmpty()) {
                Text(
                    page.summary,
                    Modifier.padding(
                        start = Spacing.L.dp,
                        end = Spacing.L.dp,
                        top = Spacing.XS.dp,
                        bottom = Spacing.L.dp,
                    ),
                    color = MaterialTheme.colorScheme.onSurface,
                    style = MemoryType.text,
                )
            }
            if (page.rows.isNotEmpty()) {
                if (page.summary.isNotEmpty()) {
                    Spacer(Modifier.height(MemoryGaps.details))
                    Hairline(MemoryGaps.none)
                }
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
            PageCard("Tasks this week and last week", ThingIcons.tracked) {
                FoldedRows(tracked.tasks, page.id + "tasks") { task -> PageRowLine(task.name, sub = taskDetails(task)) }
            }
        }
    }
    tracked.linked.forEach { group ->
        item(key = page.id + "linked" + group.kind) {
            PageCard(linkedTitle(group.kind), kindIcon(group.kind)) {
                FoldedRows(group.links, page.id + "linked" + group.kind) { link ->
                    val id = link.id
                    PageRowLine(link.name, onClick = id?.let { { onOpen(it) } }) {
                        RowEnd(trackerTime(link.minutes))
                        if (id != null) RowChevron()
                    }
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
        if (index > 0) Hairline()
        row(item)
    }
    if (hidden > 0) MoreRow(moreText(full, hidden)) { full = !full }
}

/** The metrics, two to a row, under a label of their own. */
private fun LazyListScope.metrics(page: ThingPage) {
    if (page.metrics.isEmpty()) return
    item {
        Column(Modifier.padding(top = Spacing.XS.dp)) {
            GroupLabel("Metrics")
            page.metrics.chunked(2).forEachIndexed { index, pair ->
                // The two of a row are as tall as the taller, as on the computer.
                Row(
                    Modifier
                        .fillMaxWidth()
                        .padding(top = if (index == 0) Spacing.S.dp else MemoryGaps.cards)
                        .height(IntrinsicSize.Min),
                    horizontalArrangement = Arrangement.spacedBy(MemoryGaps.cards),
                ) {
                    pair.forEach { MetricCard(it, Modifier.weight(1f).fillMaxHeight()) }
                    if (pair.size == 1) Spacer(Modifier.weight(1f))
                }
            }
        }
    }
}

/** The linked things: each opens its page. */
private fun LazyListScope.related(
    page: ThingPage,
    onOpen: (String) -> Unit,
) {
    if (page.related.isEmpty()) return
    item {
        PageCard("Related", ThingIcons.related) {
            page.related.forEachIndexed { index, related ->
                if (index > 0) Hairline(MemoryGaps.relatedInset)
                PageRowLine(
                    related.name,
                    kind = kindLabel(related.kind, related.space),
                    sub = related.line,
                    lead = {
                        // The mark of a person is a little smaller than a tile; the names still line up.
                        Box(Modifier.width(Design.tileSmall), contentAlignment = Alignment.Center) {
                            ThingLead(related.kind, related.mark, small = true)
                        }
                    },
                    onClick = { onOpen(related.id) },
                ) { RowChevron() }
            }
        }
    }
}

/** The tools it was read from, how often each, and where to choose what they may read. */
private fun LazyListScope.learnedFrom(
    page: ThingPage,
    onOpenSettings: () -> Unit,
) {
    if (page.learnedFrom.isEmpty()) return
    item {
        PageCard("Learned from", ThingIcons.learned) {
            page.learnedFrom.forEachIndexed { index, learned ->
                if (index > 0) Hairline(MemoryGaps.toolInset)
                PageRowLine(learned.tool, lead = { ToolLead(learned.tool) }) { RowEnd(learnedCount(learned)) }
            }
            SettingsNote(
                "What each tool may read is in ",
                "Settings",
                ".",
                onOpenSettings,
                Modifier.padding(start = Spacing.L.dp, end = Spacing.L.dp, bottom = MemoryGaps.card),
            )
        }
    }
}
