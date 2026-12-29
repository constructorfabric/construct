package cf.construct.mobile.core.sync

import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.PendingChat
import cf.construct.mobile.core.database.PendingTurn
import cf.construct.mobile.core.model.ChatRole
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Instant

/** The most turns the computer takes in one object. */
internal const val MAX_TURNS = 200

private const val UNKNOWN_SEEN = "unknown seen"

/** The reasons that are about one chat: the computer will not take it as it is, and the others go on. */
private val REFUSED = setOf("invalid chat", "time too far ahead", INVALID)

/**
 * The turns of the chats that the computer does not hold, chat by chat, in order and in objects that fit the computer's
 * line. The id of an object is the id of the chat, and the computer knows turns that are sent again. Where the next
 * ones go depends on the answer: when both sides wrote, the computer puts the phone's turns in a new chat, a fork, and
 * the rest of them follow there.
 */
internal class ChatTurns(
    private val copy: CopyStore,
    private val now: () -> String,
) : SyncSource {
    override val id = TURNS_TYPE

    /**
     * The chat whose turns go now; [through] is how many of its turns the computer holds once it takes the last ones.
     */
    private class Place(
        val id: String,
        val restarted: Boolean = false,
        val pending: PendingChat? = null,
        val pushed: Int = 0,
    ) {
        val through get() = (pending?.sent ?: 0) + pushed
    }

    private var at: Place? = null

    override fun waiting(): Sequence<SyncedObject> =
        sequence {
            for (chat in copy.chatsToSend()) {
                at = Place(chat)
                while (true) yield(at?.let(::next) ?: break)
            }
        }

    /** The next turns that go to [place]; null when the chat has nothing more to send now. */
    private fun next(place: Place): SyncedObject? {
        val pending = copy.pendingChat(place.id) ?: return null
        val chunk = chunkOf(place.id, pending)
        at = Place(place.id, place.restarted, pending, chunk.size)
        return if (chunk.isEmpty()) null else turnsOf(place.id, pending.seen, chunk)
    }

    override fun answered(
        sent: SyncedObject,
        answer: PutAnswer,
    ): Boolean {
        val place = at ?: return true
        val chat = (answer as? PutAnswer.Taken)?.takeIf { it.type == CHAT_TYPE }?.now
        val reason = (answer as? PutAnswer.Failed)?.reason
        at =
            when {
                chat != null -> Place(taken(place, chat), place.restarted)
                reason == UNKNOWN_SEEN -> fromItsStart(place)
                else -> null
            }
        // Any other answer is a computer that takes nothing now: the phone sends again at a later sync.
        return chat != null || reason == UNKNOWN_SEEN || reason in REFUSED
    }

    /** The computer forgot a chat the phone started: it is sent again from its start, once. */
    private fun fromItsStart(place: Place): Place? {
        if (place.pending?.phone != true || place.restarted) return null
        copy.resendFromStart(place.id)
        return Place(place.id, restarted = true)
    }

    /** Writes down what the computer did with the turns, and says which chat the rest of them go to. */
    private fun taken(
        place: Place,
        chat: SyncedObject,
    ): String {
        val fork = chat.id.takeIf { it != place.id }
        val deleted = chat.body.flag("deleted")
        when {
            // The person deleted the fork on the computer: it is not made again.
            fork != null && deleted -> copy.moveToFork(place.id, null, 0)

            deleted -> copy.markDeletedByComputer(place.id, now())

            fork != null -> copy.moveToFork(place.id, fork, place.pushed)

            else -> copy.markSent(place.id, place.through)
        }
        return fork?.takeUnless { deleted } ?: place.id
    }

    /**
     * The next turns: as many from the start of what is pending as fit in a line of [MAX_PUSH_BYTES], by the size of
     * each as it is written. A first turn that does not fit alone is split in the copy into turns of the same role that
     * follow one another. Empty when nothing can be sent (the first turn cannot be split).
     */
    private fun chunkOf(
        id: String,
        pending: PendingChat,
    ): List<PendingTurn> {
        val alone = fitsALine(id, pending.seen, pending.turns.first())
        val turns = if (alone) pending.turns else splitFirst(id, pending)
        var size = lineBytes(id, pending.seen, emptyList())
        val chunk = mutableListOf<PendingTurn>()
        for (turn in turns.take(MAX_TURNS)) {
            // The turns follow one another with a comma, the first has none.
            size += turnJson(turn).lineBytes() + if (chunk.isEmpty()) 0 else 1
            if (size > MAX_PUSH_BYTES) break
            chunk += turn
        }
        return chunk
    }

    /** The pending turns with the first split in the copy; as they were when it cannot be split. */
    private fun splitFirst(
        id: String,
        pending: PendingChat,
    ): List<PendingTurn> {
        val parts = split(id, pending.seen, pending.turns.first()) ?: return pending.turns
        copy.replacePending(id, pending.sent, 1, parts)
        return parts + pending.turns.drop(1)
    }
}

/** The [turns] of the chat [id], which follow the line of the time [seen] (none: its start). */
internal fun turnsOf(
    id: String,
    seen: String?,
    turns: List<PendingTurn>,
): SyncedObject =
    SyncedObject(
        id,
        buildJsonObject {
            put("seen", seen)
            put("turns", JsonArray(turns.map(::turnJson)))
        },
    )

private fun turnJson(turn: PendingTurn): JsonObject =
    buildJsonObject {
        put("role", if (turn.role == ChatRole.USER) "user" else "assistant")
        put("time", turn.time)
        put("text", turn.text)
    }

/**
 * The bytes of the turns by the older command, whatever the computer has. Where turns are parted must not move with an
 * update of either side: turns whose answer was lost are sent again, and the computer knows them only when they are the
 * same ones.
 */
private fun lineBytes(
    id: String,
    seen: String?,
    turns: List<PendingTurn>,
): Int = putRequest(TURNS_TYPE, turnsOf(id, seen, turns)).told(PUSH_CHAT).lineBytes()

/** True when [turn] alone, in the chat [id] after [seen], fits a line of [MAX_PUSH_BYTES]. */
private fun fitsALine(
    id: String,
    seen: String?,
    turn: PendingTurn,
): Boolean = lineBytes(id, seen, listOf(turn)) <= MAX_PUSH_BYTES

/**
 * A turn that is too long for one push of the chat [id] after the turn at [seen], as turns of the same role, each a
 * millisecond after the one before. Each part fits a line of [MAX_PUSH_BYTES] as that push is written, after the part
 * before it, so no part is split again when its turn comes. Null for a turn whose time is not one the phone wrote, and
 * for one with a character that does not fit.
 */
internal fun split(
    id: String,
    seen: String?,
    turn: PendingTurn,
): List<PendingTurn>? {
    val start = runCatching { Instant.parse(turn.time) }.getOrNull()
    val parts = mutableListOf<PendingTurn>()
    var from = 0
    while (start != null && from < turn.text.length) {
        val time = (start + parts.size.milliseconds).toString()
        val after = parts.lastOrNull()?.time ?: seen
        val to = partEnd(turn.text, from) { fitsALine(id, after, PendingTurn(turn.role, time, it)) }
        if (to == from) return null
        parts += PendingTurn(turn.role, time, turn.text.substring(from, to))
        from = to
    }
    return parts.takeIf { it.size > 1 }
}

/**
 * Where the longest part of [text] that starts at [from] and that [fits] ends. A character takes at least a byte on the
 * line, so the part is no longer than [MAX_PUSH_BYTES] characters; the two halves of a character are not parted.
 */
private fun partEnd(
    text: String,
    from: Int,
    fits: (String) -> Boolean,
): Int {
    var low = from
    var high = minOf(text.length, from + MAX_PUSH_BYTES)
    while (low < high) {
        val middle = (low + high + 1) / 2
        if (fits(text.substring(from, text.cutBefore(middle)))) low = middle else high = middle - 1
    }
    return text.cutBefore(low)
}

/** [at], or the place before it when [at] is between the two halves of a character. */
private fun String.cutBefore(at: Int): Int =
    if (at in 1 until length && this[at - 1].isHighSurrogate() && this[at].isLowSurrogate()) at - 1 else at
