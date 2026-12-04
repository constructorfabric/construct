package cf.construct.mobile.core.designsystem

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

private val barHeight = 64.dp

/**
 * The top bar of the design: a Back arrow when [onBack] is given, the [title] if there is one (the pages of the
 * tabs have none, the tab bar says where the person is) and the [actions] at the end.
 */
@Composable
fun DesignTopBar(
    modifier: Modifier = Modifier,
    title: String? = null,
    onBack: (() -> Unit)? = null,
    statusBarInset: Boolean = false,
    actions: @Composable RowScope.() -> Unit = {},
) {
    val inset = if (statusBarInset) Modifier.windowInsetsPadding(WindowInsets.statusBars) else Modifier
    Box(modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surface).then(inset)) {
        Row(
            Modifier.fillMaxWidth().height(barHeight).padding(horizontal = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (onBack != null) {
                DesignIconButton(DesignIcons.back, "Back", onBack, tint = MaterialTheme.colorScheme.onBackground)
            }
            Text(
                title.orEmpty(),
                Modifier.weight(1f).padding(start = if (onBack != null) Spacing.XS.dp else Spacing.M.dp),
                color = MaterialTheme.colorScheme.onBackground,
                fontSize = 22.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            actions()
        }
    }
}
