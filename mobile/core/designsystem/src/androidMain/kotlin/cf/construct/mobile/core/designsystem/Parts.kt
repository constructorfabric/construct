@file:Suppress("TooManyFunctions")

package cf.construct.mobile.core.designsystem

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** The sizes of the Construct Mobile design that the Android pages share. Screens take them from here. */
object Design {
    val radius = 16.dp
    val radiusSmall = 10.dp
    val radiusChip = 8.dp
    val tile = 36.dp
    val tileSmall = 28.dp
    val avatar = 36.dp
    val avatarSmall = 26.dp
    val touch = 48.dp
    val button = 44.dp
    val buttonSmall = 34.dp
    val searchHeight = 48.dp
    val chipHeight = 32.dp
    val segHeight = 40.dp
    val rowMin = 48.dp
    val dot = 9.dp
    val barHeight = 14.dp
    val barGap = 2.dp
    val barPart = 3.dp
    val progressHeight = 6.dp
    val iconSmall = 16.dp
    val icon = 24.dp
    val iconTile = 19.dp
    val iconTileSmall = 16.dp

    /** The width of the small Day and Week switch beside a period. */
    val spanSwitch = 132.dp

    /** The width of a step arrow beside a period; its height stays a touch target. */
    val step = 32.dp

    /** The large number of a card, such as the total of a period. */
    val display = 32.sp
}

private val titleSize = 17.sp
private val labelSize = 13.sp
private const val DISABLED_ALPHA = 0.45f
private val smallSize = 12.sp
private val compactSize = 11.sp
private val hintSize = 12.5f.sp

/** A white card with the design's radius; in the dark theme it has a line instead of a shadow. */
@Composable
fun DesignCard(
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(Design.radius))
            .background(MaterialTheme.colorScheme.surface),
        content = content,
    )
}

/** A card with a head: an optional leading [lead], the [title], and the [action] at its end. */
@Composable
fun TitledCard(
    title: String,
    modifier: Modifier = Modifier,
    lead: (@Composable () -> Unit)? = null,
    action: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    DesignCard(modifier) {
        Row(
            Modifier.fillMaxWidth().padding(start = Spacing.L.dp, end = Spacing.L.dp, top = Spacing.M.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
        ) {
            lead?.invoke()
            Text(
                title,
                Modifier.weight(1f),
                color = MaterialTheme.colorScheme.onBackground,
                fontSize = titleSize,
                fontWeight = FontWeight.SemiBold,
            )
            action?.invoke()
        }
        content()
    }
}

/** The line between the rows of a card; [inset] is how far from the start it begins. */
@Composable
fun RowDivider(inset: Int = Spacing.L) {
    RowDivider(inset.dp)
}

/** The line between the rows of a card, beginning [inset] from the start: after a dot, for a row that has one. */
@Composable
fun RowDivider(inset: Dp) {
    HorizontalDivider(Modifier.padding(start = inset), color = MaterialTheme.colorScheme.outlineVariant)
}

/** A row of a card: [lead], a column of [title] and [sub], and [trail]. It taps when [onClick] is given. */
@Composable
fun DesignRow(
    title: String,
    modifier: Modifier = Modifier,
    sub: String? = null,
    lead: (@Composable () -> Unit)? = null,
    trail: (@Composable RowScope.() -> Unit)? = null,
    titleColor: Color = MaterialTheme.colorScheme.onSurface,
    subMaxLines: Int = 2,
    onClick: (() -> Unit)? = null,
) {
    val tap = if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier
    Row(
        modifier
            .fillMaxWidth()
            .then(tap)
            .heightIn(min = Design.rowMin)
            .padding(horizontal = Spacing.L.dp, vertical = Spacing.M.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
    ) {
        lead?.invoke()
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, color = titleColor, fontWeight = FontWeight.Medium)
            if (sub != null) {
                Text(
                    sub,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    fontSize = labelSize,
                    maxLines = subMaxLines,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        trail?.invoke(this)
    }
}

/** The small grey text at the end of a row, such as a count or a time. */
@Composable
fun TrailText(
    text: String,
    modifier: Modifier = Modifier,
    color: Color = MaterialTheme.colorScheme.onSurfaceVariant,
) {
    Text(text, modifier, color = color, fontSize = 14.sp)
}

/** The small grey chevron at the end of a row that opens a page. */
@Composable
fun Chevron() {
    Icon(
        DesignIcons.chevronRight,
        contentDescription = null,
        Modifier.size(18.dp),
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

/** A rounded square with an icon on a soft tint of [color], or a solid one with [solid]. */
@Composable
fun Tile(
    icon: ImageVector,
    color: Color,
    modifier: Modifier = Modifier,
    small: Boolean = false,
    solid: Boolean = false,
) {
    val side = if (small) Design.tileSmall else Design.tile
    val shape = RoundedCornerShape(if (small) 7.dp else 9.dp)
    val back = if (solid) color else color.copy(alpha = 0.16f)
    Box(modifier.size(side).clip(shape).background(back), contentAlignment = Alignment.Center) {
        Icon(
            icon,
            contentDescription = null,
            Modifier.size(if (small) Design.iconTileSmall else Design.iconTile),
            tint = if (solid) Color.White else color,
        )
    }
}

/** A round avatar with the initials of a name on [color]. */
@Composable
fun Avatar(
    initials: String,
    color: Color,
    modifier: Modifier = Modifier,
    small: Boolean = false,
) {
    Box(
        modifier.size(if (small) Design.avatarSmall else Design.avatar).clip(CircleShape).background(color),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            initials,
            color = Color.White,
            fontSize = if (small) 10.sp else 13.sp,
            fontWeight = FontWeight.SemiBold,
        )
    }
}

/** The tones of a badge. */
enum class Tone { Neutral, Outline, Danger, Warning, Success, Info, Primary }

/** A small rounded label, with a dot before the text when [dot] is true and a tighter one when [compact] is. */
@Composable
fun Badge(
    text: String,
    modifier: Modifier = Modifier,
    tone: Tone = Tone.Neutral,
    dot: Boolean = false,
    compact: Boolean = false,
) {
    val scheme = MaterialTheme.colorScheme
    val (back, toned) = badgeColors(tone)
    // The small text of a plain compact badge is darker than a regular one's, as in the design.
    val fore = if (compact && tone == Tone.Neutral) scheme.onSurface else toned
    val textSize = if (compact) compactSize else smallSize
    val line =
        if (tone == Tone.Outline) {
            Modifier.border(BorderStroke(1.dp, scheme.outlineVariant), CircleShape)
        } else {
            Modifier
        }
    Row(
        modifier
            .clip(CircleShape)
            .then(line)
            .background(back)
            .padding(horizontal = if (compact) 7.dp else 8.dp, vertical = if (compact) 1.dp else 2.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (dot) Box(Modifier.size(6.dp).clip(CircleShape).background(fore))
        Text(
            text,
            color = fore,
            fontSize = textSize,
            // The design sets the line of a compact badge at 1.5 of its text; a regular one keeps the theme's line.
            lineHeight = if (compact) textSize * BADGE_LINE else TextUnit.Unspecified,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** The background and the text colour of a badge of [tone]. */
@Composable
private fun badgeColors(tone: Tone): Pair<Color, Color> {
    val design = LocalDesignColors.current
    val scheme = MaterialTheme.colorScheme
    return when (tone) {
        Tone.Neutral -> scheme.secondary to scheme.onSurfaceVariant
        Tone.Outline -> Color.Transparent to scheme.onSurfaceVariant
        Tone.Danger -> design.dangerSoft to design.dangerText
        Tone.Warning -> design.warningSoft to design.warningText
        Tone.Success -> design.successSoft to design.successText
        Tone.Info -> design.infoSoft to design.infoText
        Tone.Primary -> scheme.primary to scheme.onPrimary
    }
}

private const val BADGE_LINE = 1.5f

/** The design's line of a page's text, as a multiple of the text. */
private const val LINE = 1.4f

/** A filter chip of the design: rounded rectangle, soft blue with a check when [selected]. */
@Composable
fun DesignChip(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    count: Int? = null,
) {
    val design = LocalDesignColors.current
    val scheme = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(Design.radiusChip)
    Row(
        modifier
            .height(Design.chipHeight)
            .clip(shape)
            .background(if (selected) design.primarySoft else scheme.surface)
            .border(BorderStroke(1.dp, if (selected) Color.Transparent else scheme.outlineVariant), shape)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { this.selected = selected }
            .padding(horizontal = Spacing.M.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (selected) {
            Icon(
                DesignIcons.check,
                contentDescription = null,
                Modifier.size(Design.iconSmall),
                tint = scheme.onBackground,
            )
        }
        Text(
            label,
            color = if (selected) scheme.onBackground else scheme.onSurface,
            fontSize = 14.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
        )
        if (count != null) Text(count.toString(), color = scheme.onSurfaceVariant, fontSize = 14.sp)
    }
}

/** A row of chips that scrolls sideways. */
@Composable
fun ChipRow(
    modifier: Modifier = Modifier,
    content: @Composable RowScope.() -> Unit,
) {
    Row(
        modifier.horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
        content = content,
    )
}

/** Chips that wrap onto more lines. */
@Composable
fun ChipFlow(
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    FlowRow(
        modifier,
        horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
        verticalArrangement = Arrangement.spacedBy(Spacing.S.dp),
    ) { content() }
}

/** The segmented control of the design: one outlined pill, the picked part soft blue. */
@Composable
fun <T> Segmented(
    options: List<Pair<T, String>>,
    selected: T,
    onSelect: (T) -> Unit,
    modifier: Modifier = Modifier,
) {
    val scheme = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(percent = 50)
    Row(modifier.fillMaxWidth().clip(shape).border(BorderStroke(1.dp, scheme.outlineVariant), shape)) {
        options.forEachIndexed { index, (value, label) ->
            val on = value == selected
            if (index > 0) Box(Modifier.size(width = 1.dp, height = Design.segHeight).background(scheme.outlineVariant))
            Box(
                Modifier
                    .weight(1f)
                    .height(Design.segHeight)
                    .background(if (on) LocalDesignColors.current.primarySoft else Color.Transparent)
                    .clickable(role = Role.RadioButton) { onSelect(value) }
                    .semantics { this.selected = on },
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    label,
                    color = if (on) scheme.onBackground else scheme.onSurface,
                    fontSize = 13.5.sp,
                    fontWeight = if (on) FontWeight.SemiBold else FontWeight.Medium,
                    maxLines = 1,
                )
            }
        }
    }
}

/** The label above a group of cards: blue, not upper case. */
@Composable
fun SectionLabel(
    text: String,
    modifier: Modifier = Modifier,
) {
    Text(
        text,
        modifier.padding(horizontal = Spacing.XS.dp),
        color = LocalDesignColors.current.primaryText,
        fontSize = 14.sp,
        fontWeight = FontWeight.SemiBold,
    )
}

/** A small grey note under a group. */
@Composable
fun SectionNote(
    text: String,
    modifier: Modifier = Modifier,
) {
    Text(
        text,
        modifier.padding(horizontal = Spacing.XS.dp),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        fontSize = labelSize,
    )
}

/** The tones of an alert. */
enum class AlertTone { Info, Success, Warning }

/** A soft box with a line of text, for a result or a warning. */
@Composable
fun DesignAlert(
    text: String,
    modifier: Modifier = Modifier,
    tone: AlertTone = AlertTone.Info,
    content: (@Composable ColumnScope.() -> Unit)? = null,
) {
    val design = LocalDesignColors.current
    val back =
        when (tone) {
            AlertTone.Info -> design.infoSoft
            AlertTone.Success -> design.successSoft
            AlertTone.Warning -> design.warningSoft
        }
    Row(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(Design.radius))
            .background(back)
            .padding(horizontal = 14.dp, vertical = Spacing.M.dp),
        horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp)) {
            Text(text, color = MaterialTheme.colorScheme.onBackground, fontSize = 14.sp)
            content?.invoke(this)
        }
    }
}

/** The page's own empty state: an icon, a title and a line, centred, with the design's sizes and lines. */
@Composable
fun EmptyState(
    title: String?,
    text: String?,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    action: (@Composable () -> Unit)? = null,
) {
    Column(
        modifier.fillMaxWidth().padding(horizontal = Spacing.XL.dp, vertical = EMPTY_PADDING.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Spacing.S.dp),
    ) {
        if (icon != null) {
            Icon(
                icon,
                contentDescription = null,
                Modifier.padding(bottom = Spacing.XS.dp).size(34.dp),
                tint = MaterialTheme.colorScheme.onSurface,
            )
        }
        if (title != null) {
            Text(
                title,
                color = MaterialTheme.colorScheme.onBackground,
                fontSize = titleSize,
                lineHeight = titleSize * LINE,
                fontWeight = FontWeight.SemiBold,
            )
        }
        if (text != null) {
            Text(
                text,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                fontSize = EMPTY_TEXT.sp,
                lineHeight = EMPTY_TEXT.sp * LINE,
                textAlign = TextAlign.Center,
            )
        }
        action?.invoke()
    }
}

private const val EMPTY_PADDING = 36
private const val EMPTY_TEXT = 15

/** The tones of a button. */
enum class ButtonTone { Filled, Tonal, Outline, Ghost, Destructive }

/** A pill button of the design. */
@Composable
fun DesignButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    tone: ButtonTone = ButtonTone.Filled,
    small: Boolean = false,
    enabled: Boolean = true,
    icon: ImageVector? = null,
) {
    val design = LocalDesignColors.current
    val scheme = MaterialTheme.colorScheme
    val back: Color
    val fore: Color
    when (tone) {
        ButtonTone.Filled -> {
            back = scheme.primary
            fore = scheme.onPrimary
        }

        ButtonTone.Tonal -> {
            back = design.primarySoft
            fore = design.primaryText
        }

        ButtonTone.Outline -> {
            back = scheme.surface
            fore = scheme.onBackground
        }

        ButtonTone.Ghost -> {
            back = Color.Transparent
            fore = design.primaryText
        }

        ButtonTone.Destructive -> {
            back = design.dangerSoft
            fore = design.dangerText
        }
    }
    val shape = CircleShape
    val line =
        if (tone ==
            ButtonTone.Outline
        ) {
            Modifier.border(BorderStroke(1.dp, scheme.outlineVariant), shape)
        } else {
            Modifier
        }
    Row(
        modifier
            .height(if (small) Design.buttonSmall else Design.button)
            .clip(shape)
            .background(back)
            .then(line)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = if (small) Spacing.M.dp else 18.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp, Alignment.CenterHorizontally),
    ) {
        val alpha = if (enabled) 1f else DISABLED_ALPHA
        if (icon != null) Icon(icon, contentDescription = null, Modifier.size(18.dp), tint = fore.copy(alpha = alpha))
        Text(
            text,
            color = fore.copy(alpha = alpha),
            fontSize = if (small) 14.sp else 15.sp,
            fontWeight = FontWeight.Medium,
            maxLines = 1,
        )
    }
}

/** A round icon action with a 48 dp touch area; [width] can make it narrower, so two sit close together. */
@Composable
fun DesignIconButton(
    icon: ImageVector,
    description: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    tint: Color = MaterialTheme.colorScheme.onSurface,
    enabled: Boolean = true,
    width: Dp = Design.touch,
) {
    Box(
        modifier
            .size(width = width, height = Design.touch)
            .clip(CircleShape)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .semantics { contentDescription = description },
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            icon,
            contentDescription = null,
            Modifier.size(Design.icon),
            tint = tint.copy(alpha = if (enabled) 1f else 0.3f),
        )
    }
}

/** A thin bar showing [fraction] of its width in [color]. */
@Composable
fun ProgressLine(
    fraction: Float,
    modifier: Modifier = Modifier,
    color: Color = MaterialTheme.colorScheme.primary,
) {
    Box(
        modifier
            .fillMaxWidth()
            .height(Design.progressHeight)
            .clip(CircleShape)
            .background(LocalDesignColors.current.track),
    ) {
        Box(
            Modifier
                .fillMaxWidth(
                    fraction.coerceIn(0f, 1f),
                ).height(Design.progressHeight)
                .clip(CircleShape)
                .background(color),
        )
    }
}

/**
 * One stacked bar split by [parts] (weight, colour), with a small gap between the parts. A part is never thinner than
 * [Design.barPart], so a small share still shows.
 */
@Composable
fun StackBar(
    parts: List<Pair<Float, Color>>,
    modifier: Modifier = Modifier,
) {
    val shown = parts.filter { it.first > 0f }
    val total = shown.sumOf { it.first.toDouble() }.toFloat()
    BoxWithConstraints(
        modifier
            .fillMaxWidth()
            .height(Design.barHeight)
            .clip(CircleShape)
            .background(LocalDesignColors.current.track),
    ) {
        val room = maxWidth - Design.barGap * (shown.size - 1).coerceAtLeast(0)
        Row(horizontalArrangement = Arrangement.spacedBy(Design.barGap)) {
            shown.forEach { (weight, color) ->
                Box(
                    Modifier
                        .width((room * (weight / total)).coerceAtLeast(Design.barPart))
                        .height(Design.barHeight)
                        .background(color),
                )
            }
        }
    }
}

/** A coloured round dot. */
@Composable
fun ColorDot(
    color: Color,
    modifier: Modifier = Modifier,
) {
    Box(modifier.size(Design.dot).clip(CircleShape).background(color))
}

/** The search field of the design: a pill with a magnifier. */
@Composable
fun DesignSearch(
    value: String,
    onChange: (String) -> Unit,
    placeholder: String,
    modifier: Modifier = Modifier,
    icon: ImageVector = DesignIcons.search,
) {
    val scheme = MaterialTheme.colorScheme
    androidx.compose.foundation.text.BasicTextField(
        value = value,
        onValueChange = onChange,
        modifier = modifier.fillMaxWidth(),
        singleLine = true,
        textStyle =
            androidx.compose.ui.text
                .TextStyle(color = scheme.onBackground, fontSize = 16.sp),
        cursorBrush =
            androidx.compose.ui.graphics
                .SolidColor(scheme.primary),
        decorationBox = { inner ->
            Row(
                Modifier
                    .fillMaxWidth()
                    .height(Design.searchHeight)
                    .clip(CircleShape)
                    .background(scheme.secondary)
                    .padding(horizontal = Spacing.L.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
            ) {
                Icon(
                    icon,
                    contentDescription = null,
                    Modifier.size(18.dp),
                    tint = scheme.onSurfaceVariant,
                )
                Box(Modifier.weight(1f)) {
                    if (value.isEmpty()) {
                        Text(
                            placeholder,
                            color = scheme.onSurfaceVariant,
                            fontSize = 16.sp,
                            maxLines = 1,
                        )
                    }
                    inner()
                }
            }
        },
    )
}

/**
 * A labelled text field of a form: a small label, the field with a line, and an optional hint under it. With [lines]
 * more than one it is a field for a longer text: it grows with what is written, up to that many lines.
 */
@Composable
fun DesignField(
    label: String,
    value: String,
    onChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    placeholder: String = "",
    hint: String? = null,
    secret: Boolean = false,
    enabled: Boolean = true,
    lines: Int = 1,
    keyboard: androidx.compose.ui.text.input.KeyboardType = androidx.compose.ui.text.input.KeyboardType.Text,
) {
    val scheme = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(6.dp)
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(label, color = scheme.onSurface, fontSize = labelSize, fontWeight = FontWeight.Medium)
        androidx.compose.foundation.text.BasicTextField(
            value = value,
            onValueChange = onChange,
            enabled = enabled,
            modifier = Modifier.fillMaxWidth(),
            singleLine = lines == 1,
            maxLines = lines,
            textStyle =
                androidx.compose.ui.text
                    .TextStyle(color = scheme.onBackground, fontSize = 16.sp),
            cursorBrush =
                androidx.compose.ui.graphics
                    .SolidColor(scheme.primary),
            visualTransformation =
                if (secret) {
                    androidx.compose.ui.text.input
                        .PasswordVisualTransformation()
                } else {
                    androidx.compose.ui.text.input.VisualTransformation.None
                },
            keyboardOptions =
                androidx.compose.foundation.text
                    .KeyboardOptions(keyboardType = keyboard),
            decorationBox = { inner ->
                Box(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(min = 52.dp)
                        .clip(shape)
                        .border(BorderStroke(1.dp, scheme.outlineVariant), shape)
                        .background(scheme.surface)
                        .padding(horizontal = Spacing.M.dp, vertical = if (lines == 1) 0.dp else Spacing.M.dp),
                    contentAlignment = Alignment.CenterStart,
                ) {
                    if (value.isEmpty() && placeholder.isNotEmpty()) {
                        Text(placeholder, color = scheme.onSurfaceVariant, fontSize = 16.sp, maxLines = lines)
                    }
                    inner()
                }
            },
        )
        if (hint != null) Text(hint, color = scheme.onSurfaceVariant, fontSize = hintSize)
    }
}
