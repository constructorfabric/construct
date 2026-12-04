package cf.construct.mobile.android

import cf.construct.mobile.feature.settings.SettingsExtras
import cf.construct.mobile.feature.timetracker.TrackerExtras

/** Release builds show only what the computer sent: the Plan, a ticket's details and the like stay hidden. */
@Suppress("FunctionOnlyReturningConstant")
internal fun trackerExtras(): TrackerExtras? = null

@Suppress("FunctionOnlyReturningConstant")
internal fun settingsExtras(): SettingsExtras? = null
