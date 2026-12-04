package cf.construct.mobile.feature.settings

import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Build
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Star
import androidx.compose.ui.graphics.vector.ImageVector

/** The icons of the rows of the Settings list. */
internal object SettingsIcons {
    val collection: ImageVector get() = Icons.Filled.Info
    val model: ImageVector get() = Icons.Filled.Star
    val dashboard: ImageVector get() = Icons.Filled.Build
    val appearance: ImageVector get() = Icons.Filled.Settings
    val data: ImageVector get() = Icons.Filled.Delete
}
