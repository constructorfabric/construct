package cf.construct.mobile.feature.chat

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.StartOffset
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Spacing

/** A tool line as a small pill; [busy] puts a spinner in place of the icon, for the call that is running. */
@Composable
internal fun ToolChip(
    text: String,
    modifier: Modifier = Modifier,
    busy: Boolean = false,
    trailing: ImageVector? = null,
) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        modifier
            .clip(CircleShape)
            .background(MaterialTheme.colorScheme.secondary)
            .padding(horizontal = Spacing.M.dp, vertical = Spacing.XS.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Spacing.XS.dp),
    ) {
        if (busy) {
            CircularProgressIndicator(Modifier.size(chipIcon), strokeWidth = chatStroke)
        } else {
            Icon(ChatIcons.tool, contentDescription = null, modifier = Modifier.size(chipIcon), tint = muted)
        }
        Text(
            text,
            modifier = Modifier.weight(1f, fill = false),
            style = MaterialTheme.typography.labelMedium,
            color = muted,
            fontWeight = if (busy) FontWeight.SemiBold else FontWeight.Normal,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (trailing != null) {
            Icon(trailing, contentDescription = null, modifier = Modifier.size(chipIcon), tint = muted)
        }
    }
}

/** The round mark at the start of an answer. */
@Composable
internal fun AssistantAvatar() {
    val primary = MaterialTheme.colorScheme.primary
    Box(
        Modifier.size(chatAvatar).clip(CircleShape).background(primary.copy(alpha = AVATAR_TINT)),
        contentAlignment = Alignment.Center,
    ) {
        Icon(ChatIcons.sparkles, contentDescription = null, modifier = Modifier.size(chatAvatarIcon), tint = primary)
    }
}

/** Three dots that pulse in turn, in the place the answer will start. */
@Composable
internal fun TypingAnswer() {
    val transition = rememberInfiniteTransition(label = "typing")
    Row(
        Modifier.heightIn(min = chatAvatar).semantics { contentDescription = "Construct is typing" },
        horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        AssistantAvatar()
        repeat(TYPING_DOTS) { dot ->
            val pulse by transition.animateFloat(
                initialValue = TYPING_DIM,
                targetValue = 1f,
                animationSpec =
                    infiniteRepeatable(
                        tween(TYPING_MILLIS),
                        RepeatMode.Reverse,
                        initialStartOffset = StartOffset(dot * TYPING_MILLIS / TYPING_DOTS),
                    ),
                label = "dot$dot",
            )
            Box(
                Modifier
                    .size(typingDot)
                    .alpha(pulse)
                    .clip(CircleShape)
                    .background(MaterialTheme.colorScheme.onSurfaceVariant),
            )
        }
    }
}

private val chipIcon = 14.dp
private val typingDot = 8.dp
private const val AVATAR_TINT = 0.12f
private const val TYPING_DOTS = 3
private const val TYPING_DIM = 0.25f
private const val TYPING_MILLIS = 600
