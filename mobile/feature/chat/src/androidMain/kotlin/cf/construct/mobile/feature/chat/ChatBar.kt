package cf.construct.mobile.feature.chat

import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import cf.construct.mobile.core.designsystem.DesignIconButton
import cf.construct.mobile.core.model.ConversationOrigin
import cf.construct.mobile.core.model.DELETE_ALL_CONVERSATIONS

/** The button at the start of the bar over a chat: it opens the list of chats. */
@Composable
fun ChatHistoryButton(onClick: () -> Unit) {
    DesignIconButton(ChatIcons.history, "History", onClick, tint = MaterialTheme.colorScheme.onBackground)
}

/**
 * The actions at the end of the bar. Over a chat: a new chat, and Delete when the chat is a saved one. Over the list
 * of chats, one step down: Delete all, since a new chat is the button of the list itself. [onDelete] gets the id of
 * the chat, or [DELETE_ALL_CONVERSATIONS].
 */
@Composable
fun ChatBarActions(
    state: ChatState,
    onNew: () -> Unit,
    onDelete: (String) -> Unit,
) {
    val idle = !state.answering && !state.deleting
    if (state.historyOpen) {
        ChatMenu(
            enabled = idle && state.hasPhoneChat,
            all = true,
            deleteReachesComputer = false,
            onDelete = { onDelete(DELETE_ALL_CONVERSATIONS) },
        )
        return
    }
    val thread = state.thread
    DesignIconButton(
        ChatIcons.compose,
        "New chat",
        onNew,
        tint = MaterialTheme.colorScheme.onBackground,
        enabled = idle,
    )
    if (thread.id.isNotEmpty() && !thread.loadFailed) {
        ChatMenu(
            enabled = idle && !thread.loading,
            all = false,
            deleteReachesComputer = thread.origin != ConversationOrigin.PHONE,
            onDelete = { onDelete(thread.id) },
        )
    }
}
