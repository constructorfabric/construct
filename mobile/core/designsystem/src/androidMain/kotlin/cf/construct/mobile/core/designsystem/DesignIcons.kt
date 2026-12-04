package cf.construct.mobile.core.designsystem

import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowLeft
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Warning
import androidx.compose.ui.graphics.vector.ImageVector

/** The icons the shared parts of the design use, from the Material core set. */
object DesignIcons {
    val back: ImageVector get() = Icons.AutoMirrored.Filled.ArrowBack
    val chevronRight: ImageVector get() = Icons.AutoMirrored.Filled.KeyboardArrowRight
    val chevronLeft: ImageVector get() = Icons.Filled.KeyboardArrowLeft
    val chevronDown: ImageVector get() = Icons.Filled.KeyboardArrowDown
    val chevronUp: ImageVector get() = Icons.Filled.KeyboardArrowUp
    val more: ImageVector get() = Icons.Filled.MoreVert
    val search: ImageVector get() = Icons.Filled.Search
    val add: ImageVector get() = Icons.Filled.Add
    val check: ImageVector get() = Icons.Filled.Check
    val close: ImageVector get() = Icons.Filled.Close
    val delete: ImageVector get() = Icons.Filled.Delete
    val info: ImageVector get() = Icons.Filled.Info
    val warning: ImageVector get() = Icons.Filled.Warning
}
