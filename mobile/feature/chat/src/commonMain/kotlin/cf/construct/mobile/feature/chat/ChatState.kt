package cf.construct.mobile.feature.chat

import cf.construct.mobile.core.construct.NO_CHAT_MODEL
import cf.construct.mobile.core.construct.NO_SUCH_CONVERSATION
import cf.construct.mobile.core.keys.KEY_NOTE
import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.ConversationOrigin
import cf.construct.mobile.core.model.ConversationSummary

data class ChatState(
    val conversations: List<ConversationSummary> = emptyList(),
    val listLoading: Boolean = true,
    val listFailed: Boolean = false,
    /** The chat the page shows: the new chat the page opens on, or the one the person went on with. */
    val thread: ChatThread = ChatThread(keyNote = true),
    /** Whether the list of chats is open, one step down from the chat. */
    val historyOpen: Boolean = false,
    /** What the greeting of a new chat calls the person: the first name in the linked profile, or empty. */
    val name: String = "",
    val modelName: String = "",
    val modelReady: Boolean = false,
    val modelReadFailed: Boolean = false,
    val draft: String = "",
    val answering: Boolean = false,
    val stopping: Boolean = false,
    val deleting: Boolean = false,
    val deleteFailed: Boolean = false,
) {
    /** What the chat screens tell the person about the key before their first chat on the phone. */
    val keyNote: String get() = KEY_NOTE

    /** Whether the person has a chat that was started on this phone. Delete all removes only these. */
    val hasPhoneChat: Boolean get() = conversations.any { it.origin == ConversationOrigin.PHONE }

    /** Whether the phone has sent a message with the key: a chat started on it, or a chat of the computer it forked. */
    val hasWrittenOnPhone: Boolean get() = conversations.any { it.origin != ConversationOrigin.COMPUTER }
}

data class ChatThread(
    val id: String = "",
    val title: String = "",
    val origin: ConversationOrigin = ConversationOrigin.PHONE,
    val messages: List<ChatMessage> = emptyList(),
    val loading: Boolean = false,
    val loadFailed: Boolean = false,
    val reply: ChatReply? = null,
    /** Whether the note about the key shows above the composer. It is set when the chat opens and stays all along. */
    val keyNote: Boolean = false,
) {
    /** A new chat nobody has written in yet. */
    val isUntouched: Boolean get() = id.isEmpty() && messages.isEmpty() && reply == null && !loading && !loadFailed

    /** A chat the computer forked when it had lines the phone had not seen: the phone goes on from its own copy. */
    val continued: Boolean get() = origin == ConversationOrigin.CONTINUED

    /** What a continued chat says about itself, the same on both phones. */
    val continuedNote: String get() = CONTINUED_NOTE
}

private const val CONTINUED_NOTE =
    "This chat was continued on the phone. " +
        "The computer had newer messages in the original, so this is a separate chat."

/** A place in the thread: one message, or two or more tool lines in a row. */
sealed interface ThreadRow {
    /** The place in the thread of the row's first message. */
    val first: Int

    /** The place in the thread of the row's newest message. */
    val last: Int

    data class Message(
        val index: Int,
        val message: ChatMessage,
    ) : ThreadRow {
        override val first: Int get() = index
        override val last: Int get() = index
    }

    /** The tool lines from [first] to [last], shown as one line that opens to all of them. */
    data class Tools(
        override val first: Int,
        override val last: Int,
        val lines: List<String>,
    ) : ThreadRow {
        val summary: String get() = "Used ${lines.size} tools"
    }
}

/** The rows [messages] are shown as. The messages keep one line per call; only the showing puts them together. */
fun threadRows(messages: List<ChatMessage>): List<ThreadRow> {
    val rows = mutableListOf<ThreadRow>()
    messages.forEachIndexed { index, message ->
        val previous = rows.lastOrNull()
        val joined =
            when {
                message.role != ChatRole.TOOL -> {
                    null
                }

                previous is ThreadRow.Tools -> {
                    previous.copy(last = index, lines = previous.lines + message.text)
                }

                previous is ThreadRow.Message && previous.message.role == ChatRole.TOOL -> {
                    ThreadRow.Tools(previous.index, index, listOf(previous.message.text, message.text))
                }

                else -> {
                    null
                }
            }
        if (joined == null) {
            rows += ThreadRow.Message(index, message)
        } else {
            rows[rows.lastIndex] = joined
        }
    }
    return rows
}

/** Whether [row] is what the running answer is on now: the newest row of [messages] while [answering]. */
fun isMoving(
    row: ThreadRow,
    messages: List<ChatMessage>,
    answering: Boolean,
): Boolean = answering && row.last == messages.lastIndex

sealed interface ChatReply {
    data object Stopped : ChatReply

    data class Failed(
        val reason: String,
    ) : ChatReply {
        val modelMissing: Boolean get() = reason == NO_CHAT_MODEL
        val hasSettingsFix: Boolean get() = reason in settingsReasons
        val message: String
            get() =
                failureMessages[reason]
                    ?: providerStatus.matchEntire(reason)?.let {
                        "The provider answered with status ${it.groupValues[1]}."
                    }
                    ?: "The answer could not be completed."
    }
}

private val settingsReasons = setOf("key refused", "model not found", "unreachable", NO_CHAT_MODEL)
private val providerStatus = Regex("error ([1-5][0-9]{2})")
private const val BUSY_TEXT = "Another answer is still running."
private const val MISSING_CONVERSATION_TEXT = "This conversation is not there any more."

private val failureMessages =
    mapOf(
        "key refused" to "The provider did not accept the API key.",
        "model not found" to "The provider has no model with this name.",
        "unreachable" to "Nothing answered at the model address.",
        "timeout" to "The model did not answer in time.",
        "busy" to BUSY_TEXT,
        "an answer is already running" to BUSY_TEXT,
        "too long" to "This conversation is too long for the model. Start a new chat.",
        "cut" to "The answer was cut: the connection broke or went silent.",
        "invalid request" to "The agent did not accept the request.",
        "empty message" to "The message is empty.",
        "unknown conversation" to MISSING_CONVERSATION_TEXT,
        "request too large" to "The message is too long to send.",
        "cannot save" to "The answer could not be saved.",
        NO_CHAT_MODEL to "The model settings could not be used.",
        NO_SUCH_CONVERSATION to MISSING_CONVERSATION_TEXT,
    )
