package cf.construct.mobile.feature.memory

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Design
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.Spacing

private const val DARK = 0.5f

/** Whether the page is drawn in the dark theme. */
@Composable
internal fun inDarkTheme(): Boolean = MaterialTheme.colorScheme.surface.luminance() < DARK

/** The soft shadow under a card, no darker than the design's. */
private val shadowColor = Color(color = 0x660F172A)

/** The surface of a card: with a soft shadow on the light page, and a line round it on the dark one. */
@Composable
internal fun CardSurface(
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    val shape = RoundedCornerShape(Design.radius)
    val edge =
        if (inDarkTheme()) {
            Modifier.border(1.dp, MaterialTheme.colorScheme.outlineVariant, shape)
        } else {
            Modifier
        }
    val lift =
        if (inDarkTheme()) {
            Modifier
        } else {
            Modifier.shadow(1.dp, shape, ambientColor = shadowColor, spotColor = shadowColor)
        }
    Column(
        modifier
            .fillMaxWidth()
            .then(lift)
            .clip(shape)
            .background(MaterialTheme.colorScheme.surface)
            .then(edge),
        content = content,
    )
}

/** A card of a thing's page: a quiet [icon], the [title] and an optional [action] at the end, then its rows. */
@Composable
internal fun PageCard(
    title: String,
    icon: ImageVector,
    modifier: Modifier = Modifier,
    action: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    CardSurface(modifier) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(start = Spacing.L.dp, end = Spacing.L.dp, top = MemoryGaps.card, bottom = Spacing.XS.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
        ) {
            Icon(
                icon,
                contentDescription = null,
                Modifier.size(18.dp),
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Text(
                title,
                Modifier.weight(1f).semantics { heading() },
                color = MaterialTheme.colorScheme.onBackground,
                style = MemoryType.title,
            )
            action?.invoke()
        }
        content()
    }
}

/** The hairline between two entries of a card, from [inset] to its end. */
@Composable
internal fun Hairline(inset: Dp = Spacing.L.dp) {
    HorizontalDivider(
        Modifier.padding(start = inset),
        thickness = 0.5.dp,
        color = MaterialTheme.colorScheme.outlineVariant,
    )
}

/** The last row of a card with more to show: "Show full history (2 more)" or "Show less". */
@Composable
internal fun MoreRow(
    text: String,
    onClick: () -> Unit,
) {
    Text(
        text,
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = Spacing.L.dp, vertical = Spacing.M.dp),
        color = LocalDesignColors.current.primaryText,
        style = MemoryType.detailValue,
    )
}

/** The words of [MoreRow]: how many more there are, or that they can be hidden again. */
internal fun moreText(
    full: Boolean,
    hidden: Int,
): String = if (full) "Show less" else "Show full history ($hidden more)"

/** The label above a group of cards. */
@Composable
internal fun GroupLabel(
    text: String,
    modifier: Modifier = Modifier,
) {
    Text(
        text,
        modifier.padding(horizontal = Spacing.XS.dp).semantics { heading() },
        color = LocalDesignColors.current.primaryText,
        style = MemoryType.section,
    )
}
