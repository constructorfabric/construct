package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.database.PendingTurn
import cf.construct.mobile.core.model.ChatRole
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** The most turns the computer takes in one push. */
internal const val MAX_TURNS = 200

/**
 * The most bytes of one push line the phone writes. The computer takes 16 KiB; the rest is left for what a different
 * way of writing the same text can add.
 */
internal const val MAX_PUSH_BYTES = 15 * 1024

/** The first format of the computer that takes the phone's chats and turns, and the first that takes its deletes. */
internal const val FORMAT_PUSH = 2
internal const val FORMAT_DELETE = 3

/** What the computer answered to a push of turns or to a delete. */
internal sealed interface PushAnswer {
    /**
     * The computer holds the turns now. [id] is the chat they are in: the chat's own, or a fork that both sides wrote
     * in. [deleted] says the chat (or the fork) was deleted on the computer and nothing was stored.
     */
    class Taken(
        val id: String,
        val forked: Boolean,
        val deleted: Boolean,
    ) : PushAnswer

    /** The computer does not know the place the phone's turns follow: the chat is sent again from its start. */
    data object UnknownSeen : PushAnswer

    /** The computer will not take this chat as it is (a time too far ahead, an id it does not accept). Others go on. */
    data object Refused : PushAnswer

    /** The computer cannot take anything now (it is busy, or cannot save): the phone sends again at a later sync. */
    data object Unavailable : PushAnswer
}

private const val UNKNOWN_SEEN = "unknown seen"
private val REFUSED = setOf("invalid chat", "time too far ahead", "invalid sync request")

private fun JsonObject.refusal(): PushAnswer {
    val error = (get("error") as? JsonPrimitive)?.takeIf { it.isString }?.content
    return when {
        error == ERASING -> throw Cut()
        error == UNKNOWN_SEEN -> PushAnswer.UnknownSeen
        error in REFUSED -> PushAnswer.Refused
        else -> PushAnswer.Unavailable
    }
}

private fun JsonObject.flag(name: String): Boolean =
    (get(name) as? JsonPrimitive)?.takeUnless { it is JsonNull || it.isString }?.booleanOrNull == true

/** The line of a push of [turns] into the chat [id], which follows the line of the time [seen] (none: its start). */
internal fun pushRequest(
    id: String,
    seen: String?,
    turns: List<PendingTurn>,
): JsonObject =
    buildJsonObject {
        put("cmd", "sync-push-chat")
        put("id", id)
        put("seen", seen)
        put("turns", JsonArray(turns.map(::turnJson)))
    }

/** One turn as it is on the line of a push; its size is what the push is measured by. */
internal fun turnJson(turn: PendingTurn): JsonObject =
    buildJsonObject {
        put("role", if (turn.role == ChatRole.USER) "user" else "assistant")
        put("time", turn.time)
        put("text", turn.text)
    }

/** The bytes the line of a push takes, as it is written. */
internal fun lineBytes(
    id: String,
    seen: String?,
    turns: List<PendingTurn>,
): Int = pushRequest(id, seen, turns).toString().encodeToByteArray().size

internal fun ComputerChannel.push(request: JsonObject): PushAnswer {
    val reply = ask(request)
    val id = reply.text("id")
    return when {
        reply["ok"] != JsonPrimitive(true) -> reply.refusal()
        id == null -> PushAnswer.Unavailable
        else -> PushAnswer.Taken(id = id, forked = reply.flag("forked"), deleted = reply.flag("deleted"))
    }
}

/** Tells the computer the person deleted the chat [id] at [time]. True when the computer holds the delete now. */
internal fun ComputerChannel.delete(
    id: String,
    time: String,
): Boolean {
    val reply =
        ask(
            buildJsonObject {
                put("cmd", "sync-delete-chat")
                put("id", id)
                put("time", time)
            },
        )
    if (reply["ok"] != JsonPrimitive(true)) {
        reply.refusal()
        return false
    }
    return reply.flag("deleted")
}
