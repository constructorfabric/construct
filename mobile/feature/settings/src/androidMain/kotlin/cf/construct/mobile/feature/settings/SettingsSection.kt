package cf.construct.mobile.feature.settings

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.Chevron
import cf.construct.mobile.core.designsystem.DesignCard
import cf.construct.mobile.core.designsystem.DesignRow
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.RowDivider
import cf.construct.mobile.core.designsystem.SectionLabel
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.Tile
import cf.construct.mobile.core.designsystem.Tone
import cf.construct.mobile.core.designsystem.TrailText

/** The pages one step below the Settings list that this feature draws. The Status page is the app's own. */
internal enum class SettingsSection { Collection, Model, Setup, Appearance, Data }

/** The Settings list and the pages below it; Back (the bar's or the system's) returns to the list. */
@Suppress("LongMethod", "CyclomaticComplexMethod")
@Composable
internal fun SettingsList(
    state: SettingsState,
    actions: SettingsActions,
    options: SettingsOptions,
    statusRow: @Composable () -> Unit,
    modifier: Modifier,
) {
    var section by rememberSaveable { mutableStateOf<SettingsSection?>(null) }
    val open = section
    if (open != null) BackHandler { section = null }
    val extras = options.extras
    when {
        open == SettingsSection.Model -> {
            ModelPage(state, actions) { section = null }
        }

        open == SettingsSection.Collection && extras != null -> {
            CollectionPage(extras) { section = null }
        }

        open == SettingsSection.Setup && extras != null -> {
            SetupPage(extras, state) { section = null }
        }

        open == SettingsSection.Appearance -> {
            AppearancePage(options) { section = null }
        }

        open == SettingsSection.Data -> {
            DataPage(options) { section = null }
        }

        else -> {
            Column(
                modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Spacing.L.dp),
                verticalArrangement = Arrangement.spacedBy(Spacing.L.dp),
            ) {
                SectionLabel("Construct")
                DesignCard {
                    if (extras != null) {
                        SectionRow(
                            "Collection",
                            "What Construct reads in your tools",
                            LocalDesignColors.current.primaryText,
                            SettingsIcons.collection,
                            "${extras.liveTools} of ${extras.tools.size}",
                        ) { section = SettingsSection.Collection }
                        RowDivider(DIVIDER_INSET)
                    }
                    SectionRow(
                        "Model",
                        if (state.keyIsSet && state.model.isNotEmpty()) state.model else "No model set",
                        LocalDesignColors.current.catPurple,
                        SettingsIcons.model,
                    ) { section = SettingsSection.Model }
                    if (extras != null) {
                        RowDivider(DIVIDER_INSET)
                        SectionRow(
                            "Dashboard",
                            "Build your trackers and projects from your sessions",
                            LocalDesignColors.current.catTeal,
                            SettingsIcons.dashboard,
                            trail = { if (extras.setup.built) Badge("Built", tone = Tone.Success, dot = true) },
                        ) { section = SettingsSection.Setup }
                    }
                    RowDivider(DIVIDER_INSET)
                    statusRow()
                }
                SectionLabel("App")
                DesignCard {
                    SectionRow(
                        "Appearance",
                        null,
                        LocalDesignColors.current.catBrown,
                        SettingsIcons.appearance,
                        appearanceName(options.theme),
                    ) { section = SettingsSection.Appearance }
                    if (options.onDeleteChats != null) {
                        RowDivider(DIVIDER_INSET)
                        SectionRow(
                            "Your data",
                            "Delete chats started on this phone",
                            LocalDesignColors.current.danger,
                            SettingsIcons.data,
                        ) { section = SettingsSection.Data }
                    }
                }
                if (options.version.isNotEmpty()) {
                    Text(
                        footer(options),
                        Modifier.fillMaxWidth().padding(vertical = Spacing.XS.dp),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        style = MaterialTheme.typography.labelMedium,
                        textAlign = TextAlign.Center,
                    )
                }
            }
        }
    }
}

private const val DIVIDER_INSET = 60

/** The line under the lists: the app's version, and that the computer answers when it does. */
private fun footer(options: SettingsOptions) =
    "Construct ${options.version}" + if (options.connected) " · Connected to your computer" else ""

@Composable
private fun SectionRow(
    title: String,
    sub: String?,
    tint: androidx.compose.ui.graphics.Color,
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    trailText: String? = null,
    trail: @Composable () -> Unit = {},
    onClick: () -> Unit,
) {
    DesignRow(
        title,
        sub = sub,
        lead = { Tile(icon, tint, small = true, solid = true) },
        trail = {
            trail()
            if (trailText != null) TrailText(trailText)
            Chevron()
        },
        onClick = onClick,
    )
}

internal fun appearanceName(theme: ThemeChoice) =
    when (theme) {
        ThemeChoice.SYSTEM -> "System"
        ThemeChoice.LIGHT -> "Light"
        ThemeChoice.DARK -> "Dark"
    }
