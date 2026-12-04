package cf.construct.mobile.android

import android.content.Context
import cf.construct.mobile.feature.settings.ThemeChoice

/** Keeps the person's choice of light, dark or the phone's own theme on the phone. */
internal class Appearance(
    context: Context,
) {
    private val prefs = context.getSharedPreferences("appearance", Context.MODE_PRIVATE)

    fun load(): ThemeChoice =
        runCatching { ThemeChoice.valueOf(prefs.getString(KEY, null).orEmpty()) }.getOrDefault(ThemeChoice.SYSTEM)

    fun save(choice: ThemeChoice) {
        prefs.edit().putString(KEY, choice.name).apply()
    }
}

private const val KEY = "theme"
