package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerChannel
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** The parts a computer had before it had types: the name of the token of each, by the type that has it now. */
internal val OLDER_PARTS = mapOf(THING_TYPE to "facts", CHAT_TYPE to "chats", NUMBERS_TYPE to "dashboard")

/**
 * The computer, spoken to as one that has each of these parts as types. What it does not name as a type is asked with
 * its older commands, so the rules of each part are written once, for the types.
 */
internal fun ComputerChannel.withTypes(check: Check): ComputerChannel {
    val chats = if (CHAT_TYPE in check.typed) this else OlderChats(this)
    val memory = if (THING_TYPE in check.typed) chats else OlderMemory(chats)
    return if (NUMBERS_TYPE in check.typed) memory else OlderDashboard(memory)
}

/** The older request that lists what this one does; [renamed] is a key that has another name there. */
internal fun JsonObject.list(
    command: String,
    renamed: Pair<String, String>? = null,
): JsonObject =
    buildJsonObject {
        put("cmd", command)
        for ((key, value) in this@list) {
            if (key != "cmd" && key != "type") put(if (key == renamed?.first) renamed.second else key, value)
        }
    }

/** An object as a computer with types writes it, without its type, which is the one that was asked for. */
internal fun objectOf(
    id: String?,
    body: Map<String, JsonElement>,
): JsonObject =
    buildJsonObject {
        id?.let { put("id", it) }
        put("body", JsonObject(body))
    }

/** The items an older command gives in one list, page by page: what was not asked for yet is kept for when it is. */
internal class KeptItems {
    private var items = emptyList<JsonObject>()

    /** Takes the items of a [page]; the first page of a list starts it again. */
    fun take(
        request: JsonObject,
        page: JsonObject,
    ) {
        items = if ("after" in request) items + page.items("items") else page.items("items")
    }

    fun of(kind: String): List<JsonObject> = items.filter { it.isOf(kind) }

    /** The answer to a [request] for what came beside other objects: every item of this [kind], with this [body]. */
    fun answer(
        request: JsonObject,
        kind: String,
        body: (JsonObject) -> Map<String, JsonElement>,
    ): JsonObject =
        buildJsonObject {
            put("ok", true)
            request["token"]?.let { put("token", it) }
            put("items", JsonArray(of(kind).mapIndexed { n, item -> objectOf("$kind/$n", body(item)) }))
        }
}

internal fun JsonObject.isOf(kind: String) = text("kind") == kind

/** The page with the ones [chosen] of its items as objects; an answer with no items as it is. */
internal fun JsonObject.asObjects(chosen: (List<JsonObject>) -> List<JsonObject>): JsonObject {
    if ("items" !in this) return this
    val objects = chosen(items("items")).map { objectOf(it.text("id"), it - "kind" - "id") }
    return JsonObject(this + ("items" to JsonArray(objects)))
}
