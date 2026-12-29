package cf.construct.mobile.core.sync

import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * The items of `sync-facts` as the objects the agent gives for the types of the Memory: the things, the links between
 * them and what each tool taught. A Memory with no thing gives its old facts as things.
 */
internal fun memoryObjects(items: List<JsonObject>): Map<String, List<SyncedObject>> {
    val things = items.kind("thing").map { SyncedObject(it.text("id")!!, JsonObject(it - "kind" - "id")) }
    val facts = items.kind("fact").map { SyncedObject(it.text("id")!!, factBody(it)) }
    val links =
        items.kind("link").map {
            SyncedObject("${it.text("from")}/${it.text("link")}/${it.text("to")}", JsonObject(it - "kind"))
        }
    val learned =
        items.kind("learned").map {
            val body = mapOf("thing" to it["id"], "tool" to it["tool"], "count" to it["count"])
            SyncedObject("${it.text("id")}/${it.text("tool")}", JsonObject(body.mapValues { (_, v) -> v ?: JsonNull }))
        }
    return mapOf(THING_TYPE to things.ifEmpty { facts }, LINK_TYPE to links, LEARNED_TYPE to learned)
}

private fun List<JsonObject>.kind(kind: String) = filter { it.text("kind") == kind }

private fun factBody(fact: JsonObject): JsonObject {
    val kind = JsonPrimitive(fact.text("entity_kind")!!.lowercase())
    return JsonObject(fact - "kind" - "id" - "tool" + ("entity_kind" to kind))
}
