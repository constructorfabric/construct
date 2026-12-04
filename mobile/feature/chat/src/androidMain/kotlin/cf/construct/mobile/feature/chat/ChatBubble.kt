package cf.construct.mobile.feature.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Spacing

private val userBubbleShape =
    RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp, bottomEnd = 6.dp, bottomStart = 20.dp)

/** The person's message: a filled bubble in the primary colour, its corner at the sender squarer. */
@Composable
internal fun Modifier.userBubble(): Modifier =
    this
        .clip(userBubbleShape)
        .background(MaterialTheme.colorScheme.primary)
        .padding(horizontal = Spacing.L.dp, vertical = Spacing.M.dp)
