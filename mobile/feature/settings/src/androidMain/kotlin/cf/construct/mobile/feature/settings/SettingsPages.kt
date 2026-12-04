package cf.construct.mobile.feature.settings

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.AlertTone
import cf.construct.mobile.core.designsystem.Badge
import cf.construct.mobile.core.designsystem.ButtonTone
import cf.construct.mobile.core.designsystem.DesignAlert
import cf.construct.mobile.core.designsystem.DesignButton
import cf.construct.mobile.core.designsystem.DesignCard
import cf.construct.mobile.core.designsystem.DesignIcons
import cf.construct.mobile.core.designsystem.DesignRow
import cf.construct.mobile.core.designsystem.DesignSearch
import cf.construct.mobile.core.designsystem.DesignTopBar
import cf.construct.mobile.core.designsystem.EmptyState
import cf.construct.mobile.core.designsystem.LocalDesignColors
import cf.construct.mobile.core.designsystem.RowDivider
import cf.construct.mobile.core.designsystem.SectionNote
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.designsystem.Tile
import cf.construct.mobile.core.designsystem.TitledCard
import cf.construct.mobile.core.designsystem.Tone
import cf.construct.mobile.core.designsystem.TrailText

/** A page one step below the list: the bar with Back, and the page's cards in a scrolling column. */
@Composable
private fun SubPage(
    title: String,
    onBack: () -> Unit,
    content: @Composable () -> Unit,
) {
    Column(Modifier.fillMaxSize()) {
        DesignTopBar(title = title, onBack = onBack)
        Column(
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Spacing.L.dp),
            verticalArrangement = Arrangement.spacedBy(Spacing.L.dp),
        ) { content() }
    }
}

@Composable
internal fun AppearancePage(
    options: SettingsOptions,
    onBack: () -> Unit,
) {
    SubPage("Appearance", onBack) {
        DesignCard {
            val choices =
                listOf(
                    Triple(ThemeChoice.SYSTEM, "System", "Match your phone"),
                    Triple(ThemeChoice.LIGHT, "Light", null),
                    Triple(ThemeChoice.DARK, "Dark", null),
                )
            choices.forEachIndexed { index, (choice, name, sub) ->
                if (index > 0) RowDivider()
                DesignRow(
                    name,
                    sub = sub,
                    trail = { RadioButton(selected = options.theme == choice, onClick = null) },
                    onClick = { options.onTheme(choice) },
                )
            }
        }
    }
}

@Composable
internal fun DataPage(
    options: SettingsOptions,
    onBack: () -> Unit,
) {
    var confirm by rememberSaveable { mutableStateOf(false) }
    SubPage("Your data", onBack) {
        SectionNote("Delete what Construct keeps on this phone. A deletion cannot be undone.")
        DesignCard {
            DesignRow(
                "Delete all chats",
                sub = "Removes the chats started on this phone. The chats of your computer stay.",
                titleColor = MaterialTheme.colorScheme.error,
                onClick = { confirm = true },
            )
        }
    }
    if (confirm) {
        AlertDialog(
            onDismissRequest = { confirm = false },
            title = { Text("Delete all conversations?") },
            text = { Text("Chats started on this phone will be deleted. Chats from a computer will stay.") },
            confirmButton = {
                TextButton(onClick = {
                    confirm = false
                    options.onDeleteChats?.invoke()
                }) { Text("Yes, delete all", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { confirm = false }) { Text("Cancel") } },
        )
    }
}

@Composable
internal fun SetupPage(
    extras: SettingsExtras,
    state: SettingsState,
    onBack: () -> Unit,
) {
    val setup = extras.setup
    SubPage("Dashboard", onBack) {
        SectionNote(
            "Construct reads your recent coding sessions and builds your dashboard: your trackers, your projects and " +
                "the time you spent on them. The computer runs it.",
        )
        if (!state.keyIsSet) {
            DesignAlert(
                "No model is set, so the dashboard cannot be built. Set the model first.",
                tone = AlertTone.Warning,
            )
        } else if (!extras.collecting) {
            DesignAlert("Collection is off, so there is nothing to read.", tone = AlertTone.Warning)
        }
        DesignCard {
            Column(Modifier.padding(Spacing.L.dp), verticalArrangement = Arrangement.spacedBy(Spacing.M.dp)) {
                Text(
                    "The last 14 days hold ${setup.sessions} sessions with activity.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall,
                )
                SetupStep("Writing the session files", setup.built)
                SetupStep("Reading the sessions and building the dashboard", setup.built)
                if (setup.built) {
                    DesignAlert("The dashboard is built. What was found: ${setup.found}", tone = AlertTone.Success)
                }
            }
        }
    }
}

@Composable
private fun SetupStep(
    text: String,
    done: Boolean,
) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp)) {
        Text(text, Modifier.weight(1f), color = MaterialTheme.colorScheme.onSurface)
        if (done) {
            Badge("done", tone = Tone.Success)
        } else {
            Badge("waiting", tone = Tone.Outline)
        }
    }
}

@Suppress("LongMethod", "CyclomaticComplexMethod")
@Composable
internal fun CollectionPage(
    extras: SettingsExtras,
    onBack: () -> Unit,
) {
    var query by rememberSaveable { mutableStateOf("") }
    var opened by rememberSaveable { mutableStateOf(setOf<String>()) }
    val wanted = query.trim().lowercase()
    val narrowed = wanted.isNotEmpty()
    val groups =
        extras.groups
            .map { group ->
                group to
                    group.tools.filter {
                        !narrowed ||
                            listOf(it.name, group.title, it.reads).joinToString(" ").lowercase().contains(wanted)
                    }
            }.filter { it.second.isNotEmpty() }
    SubPage("Collection", onBack) {
        DesignCard {
            DesignRow(
                "Collect from my coding tools",
                sub = "When this is off the agent stores nothing. What is written meanwhile is never collected.",
                subMaxLines = 4,
                trail = {
                    Badge(
                        if (extras.collecting) "On" else "Off",
                        tone = if (extras.collecting) Tone.Success else Tone.Neutral,
                        dot = true,
                    )
                },
            )
        }
        PrivacyCard(extras.groups)
        DesignSearch(query, { query = it }, "Search connectors")
        if (groups.isEmpty()) {
            EmptyState("No connector called \"${query.trim()}\"", "Try another name, or clear the search.")
        } else {
            DesignCard {
                groups.forEachIndexed { index, (group, tools) ->
                    if (index > 0) RowDivider()
                    val open = narrowed || group.title in opened
                    val live = group.tools.count { extras.collecting && it.connected && it.on }
                    DesignRow(
                        group.title,
                        sub =
                            if (narrowed) {
                                "${tools.size} of ${group.tools.size}"
                            } else {
                                "${group.tools.size} tools · ${if (live > 0) "$live on" else "none on"}"
                            },
                        lead = { Tile(SettingsIcons.collection, LocalDesignColors.current.catBlue, small = true) },
                        trail = {
                            androidx.compose.material3.Icon(
                                if (open) DesignIcons.chevronUp else DesignIcons.chevronDown,
                                null,
                            )
                        },
                        onClick = { if (!narrowed) opened = if (open) opened - group.title else opened + group.title },
                    )
                    if (open) tools.forEach { tool -> ToolRow(tool, extras.collecting) }
                }
            }
        }
        SectionNote("Construct never sends anything without asking unless a tool says \"Without asking\".")
    }
}

@Composable
private fun PrivacyCard(groups: List<ConnectorGroup>) {
    val items = privacyCheck(groups)
    val review = items.count { it.tone == PrivacyTone.WARNING }
    TitledCard(
        "Privacy check",
        lead = {
            Tile(
                DesignIcons.info,
                if (review >
                    0
                ) {
                    LocalDesignColors.current.catBrown
                } else {
                    LocalDesignColors.current.catTeal
                },
                small = true,
            )
        },
    ) {
        Text(
            if (review > 0) "$review ${if (review == 1) "thing" else "things"} to review" else "All good",
            Modifier.padding(horizontal = Spacing.L.dp, vertical = Spacing.S.dp),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodySmall,
        )
        Column(
            Modifier.padding(start = Spacing.L.dp, end = Spacing.L.dp, bottom = Spacing.M.dp),
            verticalArrangement = Arrangement.spacedBy(Spacing.S.dp),
        ) {
            items.forEach { item ->
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
                ) {
                    Badge(
                        when (item.tone) {
                            PrivacyTone.WARNING -> "Review"
                            PrivacyTone.INFO -> "Note"
                            PrivacyTone.SUCCESS -> "OK"
                        },
                        tone =
                            when (item.tone) {
                                PrivacyTone.WARNING -> Tone.Warning
                                PrivacyTone.INFO -> Tone.Info
                                PrivacyTone.SUCCESS -> Tone.Success
                            },
                    )
                    Text(
                        item.text,
                        Modifier.weight(1f),
                        color = MaterialTheme.colorScheme.onSurface,
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        }
    }
}

@Suppress("CyclomaticComplexMethod")
@Composable
private fun ToolRow(
    tool: ConnectorTool,
    collecting: Boolean,
) {
    val state =
        if (!tool.connected) {
            "Not connected"
        } else if (collecting && tool.on) {
            "On"
        } else {
            "Paused"
        }
    val kind =
        if (!tool.connected) {
            Tone.Neutral
        } else if (tool.acts.isNotEmpty()) {
            Tone.Warning
        } else {
            Tone.Outline
        }
    Column(
        Modifier.fillMaxWidth().padding(horizontal = Spacing.L.dp, vertical = Spacing.M.dp),
        verticalArrangement = Arrangement.spacedBy(Spacing.S.dp),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp),
        ) {
            Text(
                tool.name,
                Modifier.weight(1f),
                color = MaterialTheme.colorScheme.onSurface,
                fontWeight = FontWeight.Medium,
            )
            Badge(
                if (!tool.connected) {
                    "Not connected"
                } else if (tool.acts.isNotEmpty()) {
                    "Can act"
                } else {
                    "Read only"
                },
                tone = kind,
            )
            Badge(state, tone = if (state == "On") Tone.Success else Tone.Neutral, dot = true)
        }
        ToolLine(if (tool.connected) "Reads" else "Will read", tool.reads)
        ToolLine(
            if (tool.connected) "Acts" else "Will act",
            if (tool.acts.isEmpty()) {
                "Nothing. Construct only reads"
            } else {
                tool.acts.joinToString(
                    "; ",
                ) { "${it.text} (${if (it.asksFirst) "asks you first" else "without asking"})" }
            },
        )
        if (tool.cant.isNotEmpty()) ToolLine(if (tool.connected) "Can't" else "Won't", tool.cant)
    }
}

@Composable
private fun ToolLine(
    name: String,
    text: String,
) {
    Row(horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp)) {
        TrailText(name, Modifier.weight(WIDTH_NAME))
        Text(
            text,
            Modifier.weight(WIDTH_TEXT),
            color = MaterialTheme.colorScheme.onSurface,
            style = MaterialTheme.typography.bodySmall,
        )
    }
}

private const val WIDTH_NAME = 0.22f
private const val WIDTH_TEXT = 0.78f
