package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.FORMAT_TYPES
import cf.construct.mobile.core.database.FORMAT_WORDS
import cf.construct.mobile.core.database.PendingChat
import cf.construct.mobile.core.database.PendingTurn
import cf.construct.mobile.core.model.WaitingAct
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Instant

/**
 * Sends what the person did on the phone to the computer, before the copy is read: the deletes first, then the
 * turns of each chat that has some the computer does not hold, in order and in pushes that fit the computer's line.
 *
 * What is sent is written down after each answer, one push at a time, so a sync that is cut sends nothing twice
 * and loses nothing: a push whose answer was lost is sent again, and the computer adds nothing for it.
 */
internal class SyncPush(
    private val channel: ComputerChannel,
    private val copy: CopyStore,
    private val sources: List<SyncSource>,
    private val now: () -> String,
) {
    private var took = false
    private var stopped = false

    /**
     * Sends everything the computer of this [format] takes (deletes, presses on suggestions, chats). True when the
     * computer took something, so what it holds (and the tokens it gives) changed.
     */
    fun run(format: Int): Boolean {
        if (format < FORMAT_PUSH) return false
        if (format >= FORMAT_DELETE) sendDeletes()
        if (format >= FORMAT_ACT) sendActs(format)
        if (channel.sendObjects(sources, format)) took = true
        for (id in stored { copy.chatsToSend() }) {
            if (stopped) break
            sendChat(id)
        }
        return took
    }

    private fun sendDeletes() {
        for (delete in stored { copy.pendingDeletes() }) {
            if (channel.delete(delete.id, delete.time)) {
                stored { copy.deleteTaken(delete.id) }
                took = true
            }
        }
    }

    /** The presses that go by a command, the oldest first. One the computer cannot take now stops the rest of them. */
    private fun sendActs(format: Int) {
        for (waiting in stored { copy.suggestionActs() }.filter { it.goesAsCommand(format) }) {
            val answer = channel.act(waiting, format)
            if (!stored { copy.write(waiting, answer) }) return
            if (answer !is ActAnswer.Refused) took = true
        }
    }

    private class Place(
        val id: String,
        val restarted: Boolean,
    )

    private fun sendChat(first: String) {
        var place: Place? = Place(first, restarted = false)
        while (place != null) place = sendNext(place)
    }

    /** One push into the chat; where the next goes, or null when the chat has nothing more to send now. */
    private fun sendNext(at: Place): Place? {
        val pending = stored { copy.pendingChat(at.id) } ?: return null
        val chunk = chunkOf(at.id, pending)
        return if (chunk.isEmpty()) null else push(at, pending, chunk)
    }

    private fun push(
        at: Place,
        pending: PendingChat,
        chunk: List<PendingTurn>,
    ): Place? =
        when (val answer = channel.push(pushRequest(at.id, pending.seen, chunk))) {
            is PushAnswer.Taken -> {
                took = true
                Place(taken(at.id, pending.sent + chunk.size, chunk.size, answer), at.restarted)
            }

            PushAnswer.UnknownSeen -> {
                // The computer forgot a chat the phone started: it is sent again from its start, once.
                if (pending.phone && !at.restarted) {
                    stored { copy.resendFromStart(at.id) }
                    Place(at.id, restarted = true)
                } else {
                    null
                }
            }

            PushAnswer.Refused -> {
                null
            }

            PushAnswer.Unavailable -> {
                stopped = true
                null
            }
        }

    /** Writes down what the computer did with a push, and says which chat the rest of the turns go to. */
    private fun taken(
        id: String,
        through: Int,
        pushed: Int,
        answer: PushAnswer.Taken,
    ): String {
        val elsewhere = answer.id != id
        return when {
            answer.deleted && elsewhere -> {
                // The computer made a fork of the chat, and the person deleted the fork there: it is not made again.
                stored { copy.moveToFork(id, null, 0) }
                id
            }

            answer.deleted -> {
                stored { copy.markDeletedByComputer(id, now()) }
                id
            }

            answer.forked && elsewhere -> {
                // Both sides wrote: the computer put the phone's turns in a new chat, and the rest of them go there.
                stored { copy.moveToFork(id, answer.id, pushed) }
                answer.id
            }

            else -> {
                stored { copy.markSent(id, through) }
                id
            }
        }
    }

    /**
     * The turns of the next push: as many from the start of what is pending as fit in a line of [MAX_PUSH_BYTES], by
     * the size of each as it is written. A first turn that does not fit alone is split in the copy into turns of the
     * same role that follow one another. Empty when nothing can be sent (the first turn cannot be split).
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
            size += turnBytes(turn) + if (chunk.isEmpty()) 0 else 1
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
        stored { copy.replacePending(id, pending.sent, 1, parts) }
        return parts + pending.turns.drop(1)
    }
}

/** False for a press that was refused, and for one that does not go to a computer of this [format] by a command. */
private fun WaitingAct.goesAsCommand(format: Int): Boolean {
    // The person's words wait for a computer that takes them.
    val wordsWait = act.words.isNotEmpty() && format < FORMAT_WORDS
    // A press with an id goes as an object of its type.
    val asObject = press.isNotEmpty() && format >= FORMAT_TYPES
    return refused == null && !wordsWait && !asObject
}

private fun turnBytes(turn: PendingTurn): Int = turnJson(turn).toString().encodeToByteArray().size

/** True when a push into the chat [id] after [seen] with [turn] alone fits a line of [MAX_PUSH_BYTES]. */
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
