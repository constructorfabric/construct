package cf.construct.mobile.core.designsystem

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

private val barHeight = 56.dp

/**
 * The top bar of the design: a Back arrow when [onBack] is given, then the [leading] actions, and the [actions] at the
 * end. No title is drawn, as on no page of the design: the tab bar says where the person is. The [title] is kept for
 * TalkBack, as a heading. A page has a bar only when it has a Back arrow or actions.
 */
@Composable
fun DesignTopBar(
    modifier: Modifier = Modifier,
    title: String? = null,
    onBack: (() -> Unit)? = null,
    statusBarInset: Boolean = false,
    leading: @Composable RowScope.() -> Unit = {},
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
            leading()
            // As tall as the bar: a node with no height is not on screen, and TalkBack skips it.
            Spacer(
                Modifier.weight(1f).fillMaxHeight().semantics {
                    if (!title.isNullOrBlank()) {
                        contentDescription = title
                        heading()
                    }
                },
            )
            actions()
        }
    }
}
