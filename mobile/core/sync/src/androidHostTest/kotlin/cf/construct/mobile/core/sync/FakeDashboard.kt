package cf.construct.mobile.core.sync

import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** The items of `sync-dashboard` and the answer of `sync-document` as the objects the agent gives for the types. */
internal fun dashboardObjects(
    items: List<JsonObject>,
    document: JsonObject?,
    zone: String,
): Map<String, List<SyncedObject>> {
    val page = JsonObject(mapOf("document" to (document ?: JsonNull), "zone" to JsonPrimitive(zone)))
    val kinds =
        mapOf(
            NUMBERS_TYPE to "numbers",
            PERIOD_TYPE to "tracker",
            SESSIONS_TYPE to "tracker-sessions",
            TASKS_TYPE to "tracker-tasks",
        )
    return kinds.mapValues { (_, kind) ->
        items.filter { it.text("kind") == kind }.map { SyncedObject(idOf(it), JsonObject(it - "kind")) }
    } + (PAGE_TYPE to listOf(SyncedObject("dashboard", page)))
}

private fun idOf(item: JsonObject): String {
    val start = item.text("start") ?: (item["input"] as? JsonObject)?.items("days")?.firstOrNull()?.text("label")
    return listOfNotNull(item.text("widget"), item.text("period"), start, item.number("part")).joinToString("/")
}
