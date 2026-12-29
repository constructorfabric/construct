package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerChannel
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** The first format of the computer that takes the phone's chats and turns, and the first that takes its deletes. */
internal const val FORMAT_PUSH = 2
internal const val FORMAT_DELETE = 3

/** The older command that gives the computer turns of a chat. */
internal const val PUSH_CHAT = "sync-push-chat"

/** True when an older computer takes objects of this type of the chats, by the commands it has for them. */
internal fun olderTakes(
    type: String,
    format: Int,
): Boolean =
    when (type) {
        TURNS_TYPE -> format >= FORMAT_PUSH
        DELETE_TYPE -> format >= FORMAT_DELETE
        else -> false
    }

/** The computer, spoken to as one that has the chats as types. */
internal fun ComputerChannel.withTypes(check: Check): ComputerChannel = if (check.typedChats) this else OlderChats(this)

/**
 * An older computer has its own commands for the chats. A request for the types of the chats is asked with them, and
 * the answer is given back as the answer for the types. Any other request goes as it is. So the rules of the chats are
 * written once, for the types.
 */
private class OlderChats(
    private val computer: ComputerChannel,
) : ComputerChannel by computer {
    override fun ask(request: JsonObject): JsonObject =
        when (request.text("cmd") to request.text("type")) {
            OBJECTS to CHAT_TYPE -> computer.ask(request.list("sync-chats")).listed { it.text("id") }
            OBJECTS to LINE_TYPE -> lines(request)
            PUT to TURNS_TYPE -> computer.ask(request.told(PUSH_CHAT)).taken()
            PUT to DELETE_TYPE -> computer.ask(request.told("sync-delete-chat")).taken()
            else -> computer.ask(request)
        }

    private fun lines(request: JsonObject): JsonObject {
        // The command gives a line no id: it is the chat and the place of the line in it, as a newer computer says.
        val chat = request.text("of")
        var place = request.number("after") ?: 0
        return computer.ask(request.list("sync-chat", "of" to "id")).listed { "$chat/${place++}" }
    }
}

/** The older request that lists what this one does; [renamed] is a key that has another name there. */
private fun JsonObject.list(
    command: String,
    renamed: Pair<String, String>? = null,
): JsonObject =
    buildJsonObject {
        put("cmd", command)
        for ((key, value) in this@list) {
            if (key != "cmd" && key != "type") put(if (key == renamed?.first) renamed.second else key, value)
        }
    }

/** The older request that gives the computer what this object says. */
internal fun JsonObject.told(command: String): JsonObject =
    buildJsonObject {
        put("cmd", command)
        put("id", getValue("id"))
        (get("body") as? JsonObject)?.forEach { (key, value) -> put(key, value) }
    }

/** The page with its items as objects, each with the [id] it has. */
private fun JsonObject.listed(id: (JsonObject) -> String?): JsonObject {
    val items = get("items") as? JsonArray ?: return this
    val objects =
        items.filterIsInstance<JsonObject>().map { item ->
            buildJsonObject {
                id(item)?.let { put("id", it) }
                put("body", JsonObject(item - "id"))
            }
        }
    return JsonObject(this + ("items" to JsonArray(objects)))
}

/** The answer to turns or to a delete: the chat, of which the older computer says only whether it is deleted. */
private fun JsonObject.taken(): JsonObject {
    if (get("ok") != JsonPrimitive(true)) return this
    val chat = buildJsonObject { put("deleted", flag("deleted")) }
    return JsonObject(this + mapOf("type" to JsonPrimitive(CHAT_TYPE), "object" to chat))
}
