package cf.construct.mobile.feature.settings

/** What the person does on the model setup. The screen passes these on and decides nothing. */
class SettingsActions(
    val onChange: (SettingsField, String) -> Unit,
    val onSave: () -> Unit,
    val onTest: () -> Unit,
    val onRemoveKey: () -> Unit,
    val onTryAgain: () -> Unit,
)

/**
 * What the Settings list offers besides the model: the parts no copy holds yet ([extras], hidden when null), the
 * look of the app, the deletion of the chats started on the phone (hidden when null), the app's version and whether
 * the computer answers, which the line under the list tells.
 */
class SettingsOptions(
    val extras: SettingsExtras? = null,
    val theme: ThemeChoice = ThemeChoice.SYSTEM,
    val onTheme: (ThemeChoice) -> Unit = {},
    val onDeleteChats: (() -> Unit)? = null,
    val version: String = "",
    val connected: Boolean = false,
)
