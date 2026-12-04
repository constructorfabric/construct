package cf.construct.mobile.android

import androidx.annotation.StringRes
import androidx.compose.ui.graphics.vector.ImageVector

/** The five pages of the app, in the order of the navigation bar. */
enum class Page(
    @StringRes val title: Int,
    val icon: ImageVector,
) {
    Chat(R.string.page_chat, PageIcons.chat),
    Glasshouse(R.string.page_glasshouse, PageIcons.glasshouse),
    Tracker(R.string.page_tracker, PageIcons.dashboard),
    Memory(R.string.page_memory, PageIcons.memory),
    Settings(R.string.page_settings, PageIcons.settings),
}
