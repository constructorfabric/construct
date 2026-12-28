package cf.construct.mobile.feature.memory

import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp

/** The design's line of a text, as a multiple of its size, and the tighter one of a large title. */
private const val LINE = 1.4f
private const val TITLE_LINE = 1.15f

/** The whole line is kept, above the first line and under the last one too, so the gaps are the design's. */
private val WholeLine = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None)

private fun type(
    size: TextUnit,
    weight: FontWeight = FontWeight.Normal,
    line: Float = LINE,
    spacing: TextUnit = TextUnit.Unspecified,
    family: FontFamily? = null,
) = TextStyle(
    fontSize = size,
    fontWeight = weight,
    lineHeight = size * line,
    letterSpacing = spacing,
    fontFamily = family,
    lineHeightStyle = WholeLine,
)

/** The texts of the Memory pages of the design. A colour is not part of them. */
internal object MemoryType {
    /** The name of a thing on its page, and the value of a metric. */
    val hero = type(size = 24.sp, weight = FontWeight.Bold, line = TITLE_LINE, spacing = (-0.02).em)
    val metric = type(size = 22.sp, weight = FontWeight.Bold, spacing = (-0.01).em)

    /** The title of the menu of a thing, and of a card. */
    val menu = type(size = 18.sp, weight = FontWeight.SemiBold)
    val title = type(size = 17.sp, weight = FontWeight.SemiBold)

    /** The text of a page, and the name of a row or a card. */
    val text = type(size = 15.sp)
    val name = type(size = 15.sp, weight = FontWeight.Medium)

    /** The label of a section, a line of a thing's details and its value, and the row that shows the rest of a card. */
    val section = type(size = 14.sp, weight = FontWeight.SemiBold)
    val detail = type(size = 14.sp)
    val detailValue = type(size = 14.sp, weight = FontWeight.Medium)

    /** The step a thing was last worked on, a quiet line, and a line of a card's key facts. */
    val step = type(size = 13.5.sp, weight = FontWeight.Medium)
    val meta = type(size = 13.sp)
    val fact = type(size = 13.sp, weight = FontWeight.Medium)

    /** When a card last changed, where an entry was read, how many more people, and the label of a box. */
    val age = type(size = 12.5.sp)
    val more = type(size = 11.5.sp)
    val micro = type(size = 11.sp, weight = FontWeight.Medium)

    /** The id of a ticket. */
    val ticket = type(size = 12.sp, weight = FontWeight.SemiBold, family = FontFamily.Monospace)
}
