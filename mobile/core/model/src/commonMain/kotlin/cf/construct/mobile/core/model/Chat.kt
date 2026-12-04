package cf.construct.mobile.core.model

/** One conversation of the list. */
data class ConversationSummary(
    val id: String,
    /** The first message, cut by the agent; it never holds more than the user typed. */
    val title: String,
    val time: String,
    val origin: ConversationOrigin = ConversationOrigin.COMPUTER,
    val preview: String = "",
)

/**
 * How a conversation began: on the [PHONE], on the [COMPUTER], or on the phone after the person continued a chat of
 * the computer in which both sides had written ([CONTINUED]: the computer made a new chat of it).
 */
enum class ConversationOrigin { PHONE, COMPUTER, CONTINUED }

enum class ChatRole { USER, ASSISTANT, TOOL }

/**
 * A message of the thread. A [ChatRole.TOOL] message is the short line of one tool call; it never
 * holds the call's arguments or result.
 */
data class ChatMessage(
    val role: ChatRole,
    val text: String,
)

/** What the agent says while it answers. */
sealed interface ChatEvent {
    data class Start(
        val conversation: String,
    ) : ChatEvent

    data class Delta(
        val text: String,
    ) : ChatEvent

    data class Tool(
        val line: String,
    ) : ChatEvent

    data class Done(
        val stopped: Boolean,
    ) : ChatEvent

    data class Error(
        val reason: String,
    ) : ChatEvent
}

data class ChatInput(
    /** An id, or empty for a new conversation. */
    val conversation: String,
    val message: String,
)

/** What `deleteConversation` takes to delete every conversation. */
const val DELETE_ALL_CONVERSATIONS = "all"
