package cf.construct.mobile.feature.settings

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class PrivacyCheckTest {
    private fun group(
        title: String,
        vararg tools: ConnectorTool,
    ) = ConnectorGroup(title, tools.toList())

    @Test
    fun aToolThatActsWithoutAskingIsAWarningAndComesFirst() {
        val items =
            privacyCheck(
                listOf(
                    group("Work", ConnectorTool("Slack", "Channels", acts = listOf(ToolAct("Send a message", false)))),
                ),
            )

        assertEquals(PrivacyTone.WARNING, items.first().tone)
        assertEquals("Slack acts without asking: send a message.", items.first().text)
    }

    @Test
    fun aToolThatAsksFirstIsANoteAndAPausedOneIsAWarning() {
        val items =
            privacyCheck(
                listOf(
                    group(
                        "Work",
                        ConnectorTool("Slack", "Channels", acts = listOf(ToolAct("Send a message", true))),
                        ConnectorTool("Cursor", "Chats", on = false),
                    ),
                ),
            )

        assertTrue(items.any { it.tone == PrivacyTone.INFO && it.text.startsWith("Slack can act") })
        assertTrue(items.any { it.tone == PrivacyTone.WARNING && it.text.startsWith("Cursor is connected but paused") })
    }

    @Test
    fun withNoPersonalChatsConnectedTheCheckSaysSo() {
        val items =
            privacyCheck(listOf(group("Personal communication", ConnectorTool("Telegram", "", connected = false))))

        assertTrue(items.any { it.tone == PrivacyTone.SUCCESS && it.text == "No personal chats are read." })
        assertEquals(items.sortedBy { it.tone.ordinal }, items)
    }
}
