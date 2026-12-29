package cf.construct.mobile.feature.status

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.SmallControls
import cf.construct.mobile.core.designsystem.Spacing

/**
 * "The computer is not reachable" with "Try again", as a row above the page: it stays until a sync works. It draws
 * nothing for any other notice (see [SyncNoticeLabel]). It shows the state it is given and syncs nothing.
 */
@Composable
fun SyncNoticeRow(
    notice: SyncNotice,
    lastSyncedAt: String?,
    onTryAgain: () -> Unit,
    modifier: Modifier = Modifier,
) {
    AnimatedVisibility(
        visible = notice == SyncNotice.NotReachable,
        modifier = modifier,
        enter = fadeIn(tween(SYNC_FADE_MILLIS)) + expandVertically(tween(SYNC_FADE_MILLIS)),
        exit = fadeOut(tween(SYNC_FADE_MILLIS)) + shrinkVertically(tween(SYNC_FADE_MILLIS)),
    ) {
        Row(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = Spacing.L.dp, vertical = Spacing.M.dp)
                .semantics(mergeDescendants = true) {},
            horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
        ) {
            NoticeIcon(SyncNotice.NotReachable)
            Column {
                NoticeText(notReachableText(lastSyncedAt))
                // No padding at the start, so "Try again" lines up with the words above it.
                TextButton(
                    onClick = onTryAgain,
                    modifier = Modifier.heightIn(min = SmallControls.action),
                    contentPadding = PaddingValues(),
                ) {
                    Text(
                        stringResource(R.string.sync_try_again),
                        style = MaterialTheme.typography.bodyMedium,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
            }
        }
    }
}

/**
 * "Syncing with your computer." and "Up to date. Synced just now.", which come and go by themselves: a small label over
 * the top of the page. It takes no room, so nothing moves under a finger, and a touch goes through it to the page.
 *
 * "Synced just now" is a polite live region, so a screen reader says it once, after what it is saying.
 */
@Composable
fun SyncNoticeLabel(
    notice: SyncNotice,
    modifier: Modifier = Modifier,
) {
    val visible = notice == SyncNotice.Syncing || notice == SyncNotice.JustSynced
    // The notice that is leaving keeps its words until it has faded.
    val shown = remember { ShownNotice(SyncNotice.Syncing) }
    if (visible) shown.notice = notice
    AnimatedVisibility(
        visible = visible,
        modifier = modifier,
        enter = fadeIn(tween(SYNC_FADE_MILLIS)),
        exit = fadeOut(tween(SYNC_FADE_MILLIS)),
    ) {
        val justSynced = shown.notice == SyncNotice.JustSynced
        // Not a Surface: that one keeps the touches from what is under it.
        Row(
            Modifier
                .padding(Spacing.S.dp)
                .background(MaterialTheme.colorScheme.surface, CircleShape)
                .border(1.dp, MaterialTheme.colorScheme.outlineVariant, CircleShape)
                .padding(horizontal = Spacing.M.dp, vertical = Spacing.S.dp)
                .semantics(mergeDescendants = true) { if (justSynced) liveRegion = LiveRegionMode.Polite },
            horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            NoticeIcon(shown.notice)
            NoticeText(stringResource(if (justSynced) R.string.sync_just_synced else R.string.sync_syncing))
        }
    }
}

@Composable
private fun NoticeText(text: String) {
    Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

private class ShownNotice(
    var notice: SyncNotice,
)

@Composable
private fun NoticeIcon(notice: SyncNotice) {
    if (notice == SyncNotice.Syncing) {
        CircularProgressIndicator(Modifier.size(SmallControls.icon), strokeWidth = SmallControls.spinnerStroke)
    } else {
        Icon(
            if (notice == SyncNotice.JustSynced) SyncIcons.check else SyncIcons.monitorOff,
            contentDescription = null,
            modifier = Modifier.size(SmallControls.icon),
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}
