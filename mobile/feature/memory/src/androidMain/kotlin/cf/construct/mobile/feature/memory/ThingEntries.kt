package cf.construct.mobile.feature.memory

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.Tone

/** One part of the quiet line of an entry. */
internal typealias Meta = @Composable () -> Unit

/**
 * One entry of a card: its [main] text (crossed out, with a check, when [done]), a quiet line of [meta] parts with dots
 * between them, and [extra] words under it.
 */
@Composable
internal fun Entry(
    main: AnnotatedString,
    meta: List<Meta>,
    done: Boolean = false,
    extra: String? = null,
) {
    val scheme = MaterialTheme.colorScheme
    Row(
        Modifier.fillMaxWidth().padding(horizontal = Spacing.L.dp, vertical = Spacing.M.dp),
        horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
    ) {
        if (done) {
            Icon(
                ThingIcons.decisions,
                contentDescription = "Done",
                Modifier.padding(top = 1.dp).size(18.dp),
                tint = LocalDesignColors.current.success,
            )
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(MemoryGaps.entry)) {
            val style = MemoryType.text.copy(textDecoration = if (done) TextDecoration.LineThrough else null)
            NameLine(main, if (done) scheme.onSurfaceVariant else scheme.onBackground, style)
            if (meta.isNotEmpty()) {
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
                    verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp),
                    itemVerticalAlignment = Alignment.CenterVertically,
                ) {
                    meta.forEachIndexed { index, part ->
                        // The dot goes with the part before it, so that no line begins with one.
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
                        ) {
                            Box(Modifier.weight(1f, fill = false)) { part() }
                            if (index < meta.lastIndex) MetaText("·")
                        }
                    }
                }
            }
            if (extra != null) Text(extra, color = scheme.onSurface, style = MemoryType.meta)
        }
    }
}

/** A quiet word of an entry's meta line. */
@Composable
internal fun MetaText(text: String) {
    Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MemoryType.meta)
}

/** The line between two entries: from their text when both are done, from the side of the card otherwise. */
@Composable
internal fun EntryDivider(
    before: Boolean,
    after: Boolean,
) = Hairline(if (before && after) DONE_INSET else Spacing.L.dp)

private val DONE_INSET = 50.dp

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
    Badge(text, tone = badgeTone, compact = true)
}

/** The parts of the quiet line of an action, a promise or a follow-up, in the design's order for each. */
private fun commitmentMeta(
    item: PageCommitment,
    todayYear: Int,
    onOpen: (String) -> Unit,
): List<Meta> {
    val details = item.details
    val due: Meta? = commitmentMark(item, todayYear)?.let { { DueBadge(it, item.tone, item.done) } }
    val who: Meta? = details.who?.takeIf { !it.you }?.let { { NameMeta(nameText(it, onOpen)) } }
    val promise: Meta? = promiseText(details, onOpen)?.let { { NameMeta(it) } }
    val ticket: Meta? = details.ticket.takeIf { it.isNotEmpty() }?.let { { TicketMeta(it) } }
    val source: Meta? = details.source?.let { { SourceMeta(it) } }
    return when (item.kind) {
        CommitmentKind.ACTION -> listOfNotNull(due, who, ticket, source)
        CommitmentKind.PROMISE -> listOfNotNull(promise ?: who, due, ticket, source)
        CommitmentKind.FOLLOW_UP -> listOfNotNull(who, due, ticket, source)
    }
}

/**
 * A card of [items]: the first open ones and the latest [done] ones, and a row that shows the rest. The card keeps
 * whether it is open under [key].
 */
private fun <T> LazyListScope.entryCard(
    title: String,
    icon: ImageVector,
    items: List<T>,
    key: String,
    done: (T) -> Boolean = { false },
    action: (@Composable () -> Unit)? = null,
    entry: @Composable (T) -> Unit,
) {
    if (items.isEmpty()) return
    item(key = key) {
        var full by rememberSaveable(key) { mutableStateOf(false) }
        var openCount = 0
        var doneCount = 0
        val shown =
            if (full) items else items.filter { if (done(it)) doneCount++ < DONE_SHOWN else openCount++ < OPEN_SHOWN }
        val hidden = items.size - shown.size
        PageCard(title, icon, action = action) {
            shown.forEachIndexed { index, item ->
                if (index > 0) EntryDivider(done(shown[index - 1]), done(item))
                entry(item)
            }
            if (hidden > 0 || full) MoreRow(moreText(full, hidden)) { full = !full }
        }
    }
}

/** The decisions, which come first as in the design. */
internal fun LazyListScope.decisions(
    page: ThingPage,
    onOpen: (String) -> Unit,
) = entryCard("Latest decisions", ThingIcons.decisions, page.decisions, page.id + "decisions") { decision ->
    val details = decision.details
    val day: Meta = { MetaText(shortDay(decision.date, page.todayYear)) }
    val who: Meta? = details.who?.let { { NameMeta(nameText(it, onOpen)) } }
    val source: Meta? = details.source?.let { { SourceMeta(it) } }
    Entry(AnnotatedString(decision.text), listOfNotNull(day, who, source))
}

/** The next actions, the promises and the follow-ups. */
internal fun LazyListScope.commitments(
    page: ThingPage,
    onOpen: (String) -> Unit,
) {
    val one: @Composable (PageCommitment) -> Unit = { item ->
        Entry(AnnotatedString(item.text), commitmentMeta(item, page.todayYear, onOpen), done = item.done)
    }
    val done = PageCommitment::done
    entryCard("Next actions", ThingIcons.actions, page.actions, page.id + "actions", done, entry = one)
    entryCard("Promises", ThingIcons.promises, page.promises, page.id + "promises", done, entry = one)
    entryCard("Follow-ups", ThingIcons.followUps, page.followUps, page.id + "followups", done, entry = one)
}

/** The questions, the open ones first; an answered one is crossed out with its answer under it. */
internal fun LazyListScope.questions(
    page: ThingPage,
    onOpen: (String) -> Unit,
) {
    val answered: (PageQuestion) -> Boolean = { it.answer.isNotEmpty() }
    entryCard("Open questions", ThingIcons.questions, page.questions, page.id + "questions", answered) { question ->
        val who: Meta? = question.details.who?.let { { NameMeta(nameText(it, onOpen)) } }
        val asked: Meta = { MetaText("asked ${shortDay(question.askedAt, page.todayYear)}") }
        Entry(
            AnnotatedString(question.text),
            listOfNotNull(who, asked),
            done = answered(question),
            extra = question.answer.takeIf { it.isNotEmpty() }?.let { "Answered: $it" },
        )
    }
}

/** Who works on the thing: each name opens the person's page, with what they do and since when. */
internal fun LazyListScope.working(
    page: ThingPage,
    onOpen: (String) -> Unit,
) = entryCard(
    "Who is working on what",
    ThingIcons.people,
    page.working,
    page.id + "working",
    action = { Badge("Now", tone = Tone.Success, dot = true, compact = true) },
) { person ->
    val since: Meta? = person.since?.let { { MetaText("Since ${shortDay(it, page.todayYear)}") } }
    val ticket: Meta? = person.ticket.takeIf { it.isNotEmpty() }?.let { { TicketMeta(it) } }
    val text =
        buildAnnotatedString {
            appendName(PageName(person.name, person.id), onOpen)
            if (person.what.isNotEmpty()) append(" — ${person.what}")
        }
    Entry(text, listOfNotNull(since, ticket))
}
