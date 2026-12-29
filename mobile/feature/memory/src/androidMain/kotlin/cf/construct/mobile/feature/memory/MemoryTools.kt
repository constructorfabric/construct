package cf.construct.mobile.feature.memory

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.withLink
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.Spacing

/** The letter that marks a tool, in place of its logo: the first letter of its name. */
internal fun toolLetter(tool: String): String = initials(tool).take(1)

/** The tools that taught the profile a thing, each a small round mark with its first letter. */
@Composable
internal fun ToolMarks(tools: List<String>) {
    if (tools.isEmpty()) return
    Row(
        Modifier.semantics { contentDescription = "Read from " + tools.joinToString() },
        horizontalArrangement = Arrangement.spacedBy(TOOL_GAP.dp),
    ) {
        tools.forEach { ToolMark(it) }
    }
}

/** One tool as a round mark with its first letter, in the colour the design gives the tool. */
@Composable
internal fun ToolMark(
    tool: String,
    size: Int = TOOL_MARK,
) {
    val color = Color(OPAQUE or toolColorOf(tool).toLong())
    Box(Modifier.size(size.dp).clip(CircleShape).background(color), contentAlignment = Alignment.Center) {
        val letter = (size * TOOL_LETTER).sp
        // The line is as tall as the letter and centred, so a small mark does not push the letter down.
        Text(
            toolLetter(tool),
            color = Color.White,
            fontSize = letter,
            fontWeight = FontWeight.Bold,
            style = LocalTextStyle.current.copy(lineHeight = letter, lineHeightStyle = CenteredLine),
        )
    }
}

private const val OPAQUE = 0xFF000000L
private const val TOOL_MARK = 16
private const val TOOL_GAP = 4
private const val TOOL_LETTER = 0.56f
private val CenteredLine = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.Both)

/** A tool as the lead of a row: a larger round mark with its first letter. */
@Composable
internal fun ToolLead(tool: String) {
    ToolMark(tool, size = TOOL_LEAD)
}

private const val TOOL_LEAD = 32

/** The line under the list: where Construct learns what it knows, and a link to choose what it reads. */
@Composable
internal fun LearnsFromNote(
    onOpenSettings: () -> Unit,
    modifier: Modifier = Modifier,
) = SettingsNote(
    "Construct learns this from your connected tools. ",
    "Choose what it reads",
    "",
    onOpenSettings,
    modifier.padding(horizontal = Spacing.XS.dp),
)

/** A quiet line of text with a [link] to Settings in it, between [before] and [after]. */
@Composable
internal fun SettingsNote(
    before: String,
    link: String,
    after: String,
    onOpenSettings: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val ink = LocalDesignColors.current.primaryText
    val text =
        buildAnnotatedString {
            append(before)
            val style = TextLinkStyles(SpanStyle(color = ink, fontWeight = FontWeight.Medium))
            withLink(LinkAnnotation.Clickable("settings", style) { onOpenSettings() }) { append(link) }
            append(after)
        }
    Text(text, modifier, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MemoryType.meta)
}
