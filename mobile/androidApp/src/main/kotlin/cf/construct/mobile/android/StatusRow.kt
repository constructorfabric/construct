package cf.construct.mobile.android

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.Chevron
import cf.construct.mobile.core.designsystem.DesignRow
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.Tile
import cf.construct.mobile.core.designsystem.Tone
import cf.construct.mobile.feature.status.ConnectionStatus
import cf.construct.mobile.feature.status.ConnectionStatusKind

/** The Status row of the Settings list: the agent on the computer, with the state of the connection as a badge. */
@Composable
internal fun StatusSettingsRow(
    connection: ConnectionStatus,
    open: () -> Unit,
) {
    DesignRow(
        "Status",
        sub = "Construct agent on your computer",
        lead = { Tile(PageIcons.activity, LocalDesignColors.current.success, small = true, solid = true) },
        trail = {
            Badge(connection.kind.badge, tone = connection.kind.tone(), dot = true)
            Chevron()
        },
        modifier = Modifier.testTag("open-computer"),
        onClick = open,
    )
}

/** The tone of the badge of a state: green when the computer answers, red when it cannot be reached. */
internal fun ConnectionStatusKind.tone(): Tone =
    when (this) {
        ConnectionStatusKind.Connected -> {
            Tone.Success
        }

        ConnectionStatusKind.Checking, ConnectionStatusKind.NotPaired -> {
            Tone.Neutral
        }

        ConnectionStatusKind.NetworkPermission, ConnectionStatusKind.PhoneUpdate,
        ConnectionStatusKind.ComputerUpdate,
        -> {
            Tone.Warning
        }

        ConnectionStatusKind.NoNetwork, ConnectionStatusKind.Unreachable, ConnectionStatusKind.StorageError -> {
            Tone.Danger
        }
    }
