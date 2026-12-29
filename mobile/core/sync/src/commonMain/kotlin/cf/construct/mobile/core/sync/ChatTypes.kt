package cf.construct.mobile.core.sync

import cf.construct.mobile.core.database.COMPUTER_ORIGIN
import cf.construct.mobile.core.database.ChatOnCopy
import cf.construct.mobile.core.database.ChatUpdate
import cf.construct.mobile.core.database.ChatsUpdate
import cf.construct.mobile.core.database.CopiedLine
import cf.construct.mobile.core.database.CopyStore
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** A chat of the computer, without its lines. */
internal const val CHAT_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.chat.head.v1~"

/** A line of a chat; it belongs to the chat. */
internal const val LINE_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.chat.line.v1~"

/** Turns the person wrote in a chat. The id of the object is the id of the chat. */
internal const val TURNS_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.chat.turns.v1~"

/** The person deleted a chat. The id of the object is the id of the chat. */
internal const val DELETE_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.chat.delete.v1~"

/** The chats of the computer: the list of them, and the lines of each that the copy does not hold yet. */
internal class Chats(
    private val copy: CopyStore,
    private val now: () -> String,
) : SyncType {
    override val id = CHAT_TYPE

    override val step = SyncStep.CHATS

    override fun keptToken(): String? = copy.syncRecord().chatsToken

    override fun read(
        objects: List<SyncedObject>,
        more: TypeReader,
    ): () -> Unit {
        val held = stored { copy.heldChats() }.associateBy(ChatOnCopy::id)
        val headers = objects.mapNotNull(::chatHeader)
        val chats =
            headers.mapIndexed { index, header ->
                more.progress(index, headers.size)
                chat(header, held[header.id], more)
            }
        more.progress(headers.size, headers.size, done = true)
        val update = ChatsUpdate(more.token, chats)
        return { copy.replaceChats(update) }
    }

    /**
     * A chat that grew is read from the line the copy stops at. A chat the copy holds more lines of than the
     * computer counts is read whole and replaces it, and a chat that has the lines it should is not read at all.
     * A chat the computer deleted has no lines to read, and a chat the copy keeps for itself (the person deleted it, or
     * it has turns the computer does not hold yet) is not read either: what the phone has is not replaced by what the
     * computer has. A chat that began on the phone is never replaced either, but when the computer holds more lines of
     * it than the phone sent (the person went on in it there), those lines are read and follow the phone's.
     */
    private fun chat(
        header: ChatHeader,
        held: ChatOnCopy?,
        more: TypeReader,
    ): ChatUpdate {
        val origin = header.origin ?: COMPUTER_ORIGIN
        val deletedAt = header.deletedAt?.ifEmpty { now() }
        return when {
            deletedAt != null -> ChatUpdate(header.id, "", null, 0, emptyList(), origin, deletedAt)
            held?.kept == true -> ChatUpdate(header.id, header.title, null, held.items, emptyList(), origin)
            held?.phone == true -> chatFrom(held.items, header, more)
            else -> chatFrom(held?.takeIf { it.items <= header.count && it.timed }?.items ?: 0, header, more)
        }
    }

    /** The lines of a chat from the line [from] on, none when the computer holds no more. */
    private fun chatFrom(
        from: Int,
        header: ChatHeader,
        more: TypeReader,
    ): ChatUpdate {
        val lines =
            if (from < header.count) more.belongingTo(header.id, LINE_TYPE, from).map(::chatLine) else emptyList()
        return ChatUpdate(
            header.id,
            header.title,
            lines.lastOrNull()?.time ?: header.started.takeIf { from == 0 },
            from,
            lines.map { CopiedLine(it.message, it.time.orEmpty()) },
            header.origin ?: COMPUTER_ORIGIN,
        )
    }
}

/** The chats the person deleted on the phone, that the computer does not know of yet. */
internal class ChatDeletes(
    private val copy: CopyStore,
) : SyncSource {
    override val id = DELETE_TYPE

    override fun waiting(): Sequence<SyncedObject> =
        copy.pendingDeletes().asSequence().map { SyncedObject(it.id, buildJsonObject { put("time", it.time) }) }

    /** A delete the computer cannot take now goes again at a later sync, and holds back no other. */
    override fun answered(
        sent: SyncedObject,
        answer: PutAnswer,
    ): Boolean {
        val chat = (answer as? PutAnswer.Taken)?.takeIf { it.type == CHAT_TYPE }?.now
        if (chat?.body?.flag("deleted") == true) copy.deleteTaken(sent.id)
        return true
    }
}
