package cf.construct.mobile.feature.memory

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Design
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.Spacing
import kotlinx.coroutines.launch

private val menuRadius = 28.dp
private val menuSide = 20.dp
private const val GRABBER_ALPHA = 0.5f

/** The menu of the thing [name], up from the foot of the screen. The page only reads, so it has the one thing to do. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ThingMenu(
    name: String,
    onAsk: () -> Unit,
    onClose: () -> Unit,
) {
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    val scheme = MaterialTheme.colorScheme
    ModalBottomSheet(
        onDismissRequest = onClose,
        sheetState = sheet,
        shape = RoundedCornerShape(topStart = menuRadius, topEnd = menuRadius),
        containerColor = scheme.surface,
        scrimColor = LocalDesignColors.current.scrim,
        dragHandle = {
            Box(
                Modifier
                    .padding(top = Spacing.L.dp)
                    .size(width = 32.dp, height = 4.dp)
                    .clip(CircleShape)
                    .background(scheme.onSurfaceVariant.copy(alpha = GRABBER_ALPHA)),
            )
        },
    ) {
        Text(
            name,
            Modifier.padding(start = menuSide, end = menuSide, top = 10.dp, bottom = 14.dp).semantics { heading() },
            color = scheme.onBackground,
            style = MemoryType.menu,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        Row(
            Modifier
                .fillMaxWidth()
                // The sheet goes first, so that it does not stay over the page that opens.
                .clickable(role = Role.Button) {
                    scope.launch { sheet.hide() }.invokeOnCompletion {
                        onClose()
                        onAsk()
                    }
                }.heightIn(min = Design.rowMin)
                .padding(horizontal = menuSide, vertical = MemoryGaps.row),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
        ) {
            Icon(ThingIcons.ask, contentDescription = null, Modifier.size(20.dp), tint = scheme.onSurface)
            Text("Ask Construct", color = scheme.onBackground, style = MemoryType.name)
        }
        Box(Modifier.padding(bottom = Spacing.M.dp))
    }
}
