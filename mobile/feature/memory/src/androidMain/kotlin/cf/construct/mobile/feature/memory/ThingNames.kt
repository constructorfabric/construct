package cf.construct.mobile.feature.memory

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withLink
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.LocalDesignColors

/** A line of text in which each name that has a page is quietly underlined and opens it. */
@Composable
internal fun NameLine(
    text: AnnotatedString,
    color: Color,
    style: TextStyle,
) {
    var layout by remember(text) { mutableStateOf<TextLayoutResult?>(null) }
    val line = color.copy(alpha = UNDERLINE_ALPHA)
    Text(
        text,
        // The line under a name is fainter than the name, which a text's own underline cannot be.
        Modifier.drawBehind { layout?.let { underlineLinks(it, line) } },
        color = color,
        style = style,
        onTextLayout = { layout = it },
    )
}

private fun DrawScope.underlineLinks(
    layout: TextLayoutResult,
    color: Color,
) {
    val text = layout.layoutInput.text
    text.getLinkAnnotations(0, text.length).forEach { link ->
        val last = layout.getLineForOffset(link.end - 1)
        for (line in layout.getLineForOffset(link.start)..last) {
            val from = maxOf(link.start, layout.getLineStart(line))
            val to = minOf(link.end, layout.getLineEnd(line, visibleEnd = true))
            if (from >= to) continue
            val y = layout.getLineBaseline(line) + UNDERLINE_BELOW.toPx()
            drawLine(
                color,
                Offset(layout.getBoundingBox(from).left, y),
                Offset(layout.getBoundingBox(to - 1).right, y),
                strokeWidth = 1.dp.toPx(),
            )
        }
    }
}

private const val UNDERLINE_ALPHA = 0.35f
private val UNDERLINE_BELOW = 3.dp

/** Adds [name] to the text: a link to its page when it has one. */
internal fun AnnotatedString.Builder.appendName(
    name: PageName,
    onOpen: (String) -> Unit,
) {
    val id = name.id
    if (id == null) {
        append(name.text)
    } else {
        // No style of its own: the name keeps the colour of its line, not the theme's blue of a link.
        withLink(LinkAnnotation.Clickable(id, TextLinkStyles()) { onOpen(id) }) { append(name.text) }
    }
}

/** Who an entry is about: "Maria Lopez". */
internal fun nameText(
    name: PageName,
    onOpen: (String) -> Unit,
): AnnotatedString = buildAnnotatedString { appendName(name, onOpen) }

/** Who promised it to whom: "You → Omar Haddad", "Priya Shah → you". Null when the profile names no one. */
internal fun promiseText(
    details: PageDetails,
    onOpen: (String) -> Unit,
): AnnotatedString? {
    val from = details.from
    val to = details.to
    if (from == null && to == null) return null
    return buildAnnotatedString {
        if (from == null || from.you) append("You") else appendName(from, onOpen)
        append(" → ")
        if (to == null || to.you) append("you") else appendName(to, onOpen)
    }
}

/** A quiet line of an entry that names someone. */
@Composable
internal fun NameMeta(text: AnnotatedString) =
    NameLine(text, MaterialTheme.colorScheme.onSurfaceVariant, MemoryType.meta)

/** Where an entry was read: the mark of the tool and "Zulip: DM with Maria". */
@Composable
internal fun SourceMeta(source: PageSource) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(MemoryGaps.parts),
    ) {
        if (source.tool.isNotEmpty()) ToolMark(source.tool)
        Text(source.text, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MemoryType.age)
    }
}

/** The id of a ticket, as the design draws one. */
@Composable
internal fun TicketMeta(id: String) = Text(id, color = LocalDesignColors.current.primaryText, style = MemoryType.ticket)
