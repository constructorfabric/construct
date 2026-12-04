package cf.construct.mobile.feature.memory

import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.DateRange
import androidx.compose.material.icons.filled.Face
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Person
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.ThumbUp
import androidx.compose.ui.graphics.vector.ImageVector

/** The icon of a kind of thing. */
internal fun kindIcon(kind: String): ImageVector =
    when (kind) {
        "project" -> Icons.Filled.DateRange
        "product" -> Icons.Filled.Star
        "activity" -> Icons.Filled.ThumbUp
        "team", "partner", "customer" -> Icons.Filled.Face
        "person" -> Icons.Filled.Person
        "competitor" -> Icons.Filled.Home
        else -> Icons.Filled.Info
    }
