package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.database.TypeUpdate
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** A type the phone sends to the computer. */
interface SyncSource {
    val id: String

    /**
     * What waits, in the order it goes. Sent again, an object is the same, so none is done twice. The next one is asked
     * for only after [answered], so it may depend on the answer to the one before.
     */
    fun waiting(): Sequence<SyncedObject>

    /** Writes down what the computer answered to [sent]. False when the rest of this type waits for a later sync. */
    fun answered(
        sent: SyncedObject,
        answer: PutAnswer,
    ): Boolean
}

/** What the computer answered to an object of the phone. */
sealed interface PutAnswer {
    /** It took the object, and keeps [now] of [type] because of it: null when there is no such object any more. */
    data class Taken(
        val type: String,
        val now: SyncedObject?,
    ) : PutAnswer

    /** It took the object, and the phone cannot read what it keeps because of it: that comes with the list. */
    data object Unread : PutAnswer

    /** Nothing was done, for the computer's own word (never a text of the object). */
    data class Failed(
        val reason: String,
    ) : PutAnswer
}

internal const val INVALID = "invalid sync request"

/** Sends what waits of each type the computer takes. True when it took something. */
internal fun ComputerChannel.sendObjects(
    sources: List<SyncSource>,
    check: Check,
): Boolean = sources.filter { check.takes(it.id) }.map(::sendAll).any { it }

private fun ComputerChannel.sendAll(source: SyncSource): Boolean {
    var took = false
    var goesOn = true
    val waiting = stored { source.waiting().iterator() }
    while (goesOn && stored { waiting.hasNext() }) {
        val one = stored { waiting.next() }
        val answer = put(source.id, one)
        if (answer !is PutAnswer.Failed) took = true
        goesOn = stored { source.answered(one, answer) }
    }
    return took
}

internal const val PUT = "sync-put"

/** The line that gives the computer one object. */
internal fun putRequest(
    type: String,
    one: SyncedObject,
): JsonObject =
    buildJsonObject {
        put("cmd", PUT)
        put("type", type)
        put("id", one.id)
        put("body", one.body)
    }

/** The bytes the line takes, as it is written. */
internal fun JsonObject.lineBytes(): Int = toString().encodeToByteArray().size

/** Gives the computer one object. One that is longer than the computer reads is not sent: it would cut every sync. */
private fun ComputerChannel.put(
    type: String,
    one: SyncedObject,
): PutAnswer {
    val request = putRequest(type, one)
    val reply = if (request.lineBytes() > MAX_PUT_BYTES) null else ask(request)
    return when {
        reply == null -> PutAnswer.Failed(INVALID)
        reply["ok"] == JsonPrimitive(true) -> taken(reply)
        else -> PutAnswer.Failed(reply.text("error").orEmpty().also { if (it == ERASING) throw Cut() })
    }
}

/** Only a computer that says so has no such object any more: an answer the phone cannot read removes nothing. */
private fun taken(reply: JsonObject): PutAnswer {
    val type = reply.text("type")
    val id = reply.text("id")
    val now = reply["object"]
    return when {
        type == null || id == null -> PutAnswer.Unread
        now == JsonNull -> PutAnswer.Taken(type, null)
        now is JsonObject -> PutAnswer.Taken(type, SyncedObject(id, now))
        else -> PutAnswer.Unread
    }
}
