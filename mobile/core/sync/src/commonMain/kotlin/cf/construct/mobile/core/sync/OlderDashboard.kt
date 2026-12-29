package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerChannel
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * An older computer has one command for what it counts: the numbers and the Time tracker, all in one list; and one for
 * the page. The numbers are asked with the first, and what comes beside them is kept here until it is asked for, which
 * is after the last page of the numbers.
 */
internal class OlderDashboard(
    private val computer: ComputerChannel,
) : ComputerChannel by computer {
    private val kept = KeptItems()

    override fun ask(request: JsonObject): JsonObject =
        when (request.text("type").takeIf { request.text("cmd") == OBJECTS }) {
            NUMBERS_TYPE -> numbers(request)
            PAGE_TYPE -> page()
            PERIOD_TYPE -> kept.answer(request, "tracker") { it - "kind" }
            SESSIONS_TYPE -> kept.answer(request, "tracker-sessions") { it - "kind" }
            TASKS_TYPE -> kept.answer(request, "tracker-tasks") { it - "kind" }
            else -> computer.ask(request)
        }

    private fun numbers(request: JsonObject): JsonObject {
        val page = computer.ask(request.list("sync-dashboard"))
        kept.take(request, page)
        return page.asObjects { items -> items.filter { it.isOf("numbers") }.map(::named) }
    }

    /** The page has the token of the numbers, so one that changed after them is seen by it. */
    private fun page(): JsonObject {
        val reply = computer.ask(buildJsonObject { put("cmd", "sync-document") })
        if (reply["ok"] != JsonPrimitive(true)) return reply
        val body = mapOf("document" to (reply["document"] ?: JsonNull), "zone" to (reply["zone"] ?: JsonNull))
        return JsonObject(reply - body.keys + ("items" to JsonArray(listOf(objectOf("dashboard", body)))))
    }
}

/** The numbers with the id a newer computer gives them: the widget, the period and its first day. */
private fun named(item: JsonObject): JsonObject {
    val day = (item["input"] as? JsonObject)?.items("days")?.firstOrNull()?.text("label")
    val id = listOfNotNull(item.text("widget"), item.text("period"), day).joinToString("/")
    return JsonObject(item + ("id" to JsonPrimitive(id)))
}
