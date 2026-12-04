package cf.construct.mobile.feature.settings

/** How the app is dressed: as the phone is, or always light or dark. */
enum class ThemeChoice { SYSTEM, LIGHT, DARK }

/** What a tool may do for the person, and whether it asks first. */
data class ToolAct(
    val text: String,
    val asksFirst: Boolean,
)

/** A tool the computer reads from: what it reads, what it may do, what it never does. */
data class ConnectorTool(
    val name: String,
    val reads: String,
    val acts: List<ToolAct> = emptyList(),
    val cant: String = "",
    val connected: Boolean = true,
    val on: Boolean = true,
)

data class ConnectorGroup(
    val title: String,
    val tools: List<ConnectorTool>,
)

/** The state of the dashboard setup that the computer runs: not built, building or built. */
data class DashboardSetup(
    val built: Boolean,
    val sessions: Int = 0,
    val found: String = "",
)

/** One line of the privacy check. */
data class PrivacyItem(
    val tone: PrivacyTone,
    val text: String,
)

enum class PrivacyTone { WARNING, INFO, SUCCESS }

/**
 * What the Settings page shows that no copy holds yet: the computer's collection and its dashboard setup. A build
 * that has none passes `null` and the page hides them, until the computer sends them. Debug builds fill them.
 */
data class SettingsExtras(
    val collecting: Boolean,
    val groups: List<ConnectorGroup>,
    val setup: DashboardSetup,
) {
    val tools: List<ConnectorTool> get() = groups.flatMap { it.tools }
    val liveTools: Int get() = tools.count { collecting && it.connected && it.on }
}

/** The privacy check of the collection: what is worth a second look, the warnings first. */
fun privacyCheck(groups: List<ConnectorGroup>): List<PrivacyItem> {
    val tools = groups.flatMap { it.tools }.filter { it.connected }
    val items = mutableListOf<PrivacyItem>()
    for (tool in tools) {
        for (act in tool.acts.filter { !it.asksFirst }) {
            items +=
                PrivacyItem(
                    PrivacyTone.WARNING,
                    "${tool.name} acts without asking: ${act.text.replaceFirstChar { it.lowercase() }}.",
                )
        }
    }
    val asking = tools.filter { tool -> tool.acts.any { it.asksFirst } }
    if (asking.isNotEmpty()) {
        items +=
            PrivacyItem(
                PrivacyTone.INFO,
                "${asking.joinToString { it.name }} can act for you, but always ask you first.",
            )
    }
    for (tool in tools.filter { !it.on }) {
        items +=
            PrivacyItem(
                PrivacyTone.WARNING,
                "${tool.name} is connected but paused. Disconnect it if you don't use it, " +
                    "so Construct keeps no access.",
            )
    }
    val personal =
        groups
            .firstOrNull { it.title == "Personal communication" }
            ?.tools
            ?.filter { it.connected }
            .orEmpty()
    items +=
        if (personal.isEmpty()) {
            PrivacyItem(PrivacyTone.SUCCESS, "No personal chats are read.")
        } else {
            PrivacyItem(PrivacyTone.WARNING, "Personal chats are read from ${personal.joinToString { it.name }}.")
        }
    items +=
        PrivacyItem(
            PrivacyTone.SUCCESS,
            "Nothing is ever sent, deleted or paid without you: every other action asks first.",
        )
    return items.sortedBy { it.tone.ordinal }
}
