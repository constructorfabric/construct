package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.database.FORMAT_TYPES
import cf.construct.mobile.core.database.TypeUpdate
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** An object of the sync: its [id] among the objects of its type, and what it is. */
data class SyncedObject(
    val id: String,
    val body: JsonObject,
)

/**
 * A type the phone reads from the computer. The sync asks for its objects when the computer's token for them changed,
 * and knows nothing else of it: a new type is one more of these, given to the [SyncEngine]. Its objects are in tables
 * of the copy, which empties them when the computer erases them or another one is paired.
 */
interface SyncType {
    /** The GTS id of the type with its version. A type of the computer that the phone has none of is not read. */
    val id: String

    /** The token the copy keeps for the objects it holds; null when it holds none of them. */
    fun keptToken(): String?

    /**
     * Every object of the type, in the computer's order. An object the phone cannot read is left out. What is given
     * back writes them into the copy, in the one transaction of the whole sync.
     */
    fun read(objects: List<SyncedObject>): () -> Unit
}

/** A type the phone sends to the computer. */
interface SyncSource {
    val id: String

    /** What waits, in the order it goes. The id of each is the same every time it is sent, so none is done twice. */
    fun waiting(): List<SyncedObject>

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

/** The most times a part is read again when it keeps changing under the reader. */
private const val MAX_READS = 3

/**
 * Reads a part when the computer can give it (it has a token) and the copy does not hold that token. A part the
 * computer cannot give now is left as it is, and read at a later sync: the others are not held back by it.
 */
internal fun <T> changed(
    now: String?,
    kept: String?,
    read: () -> T,
): T? = if (now == null || now == kept) null else readAgainWhenPartsMoved(read)

private fun <T> readAgainWhenPartsMoved(read: () -> T): T? {
    repeat(MAX_READS) {
        try {
            return read()
        } catch (_: PartChanged) {
            // The pages did not fit together: read it again.
        } catch (_: PartUnavailable) {
            return null
        }
    }
    throw Cut()
}

/** Reads the types the phone knows of the ones the computer has, each when it changed. */
internal fun ComputerChannel.typeUpdates(
    types: List<SyncType>,
    check: Check,
): List<TypeUpdate> =
    types.mapNotNull { type ->
        changed(check.types[type.id], stored { type.keptToken() }) {
            val read = objects(type.id)
            TypeUpdate(type.id, read.token, type.read(read.items.mapNotNull(::syncedObject)))
        }
    }

/** Every object of a type. */
private fun ComputerChannel.objects(type: String): Pages =
    allPages { after, pinned ->
        page(
            buildJsonObject {
                put("cmd", "sync-objects")
                put("type", type)
                if (after > 0) put("after", after)
                if (pinned != null) put("token", pinned)
            },
        )
    }

private fun syncedObject(item: JsonObject): SyncedObject? {
    val id = item.text("id") ?: return null
    return (item["body"] as? JsonObject)?.let { SyncedObject(id, it) }
}

/** Sends what waits of each type. True when the computer took something. One before format 8 takes no objects. */
internal fun ComputerChannel.sendObjects(
    sources: List<SyncSource>,
    format: Int,
): Boolean {
    if (format < FORMAT_TYPES) return false
    return sources.map(::sendAll).any { it }
}

private fun ComputerChannel.sendAll(source: SyncSource): Boolean {
    var took = false
    for (one in stored { source.waiting() }) {
        val answer = put(source.id, one)
        if (answer !is PutAnswer.Failed) took = true
        if (!stored { source.answered(one, answer) }) break
    }
    return took
}

/** Gives the computer one object. One that is longer than the computer reads is not sent: it would cut every sync. */
private fun ComputerChannel.put(
    type: String,
    one: SyncedObject,
): PutAnswer {
    val request =
        buildJsonObject {
            put("cmd", "sync-put")
            put("type", type)
            put("id", one.id)
            put("body", one.body)
        }
    val reply = if (request.toString().encodeToByteArray().size > MAX_PUSH_BYTES) null else ask(request)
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
