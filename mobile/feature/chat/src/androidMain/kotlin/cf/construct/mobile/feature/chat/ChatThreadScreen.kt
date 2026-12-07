package cf.construct.mobile.feature.chat

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.StartOffset
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.SmallControls
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter

/**
 * The chat the Chat page opens on: a welcome for a new chat, else the messages, with the composer below. The bar
 * over it belongs to the page's frame, which has the chat's actions.
 */
@Composable
fun ChatThreadScreen(
    state: ChatState,
    actions: ChatThreadActions,
    modifier: Modifier = Modifier,
) {
    val thread = state.thread
    Column(modifier.fillMaxSize()) {
        Box(Modifier.weight(1f).fillMaxWidth()) {
            when {
                thread.loading -> {
                    ChatLoading("Loading the conversation", Modifier.align(Alignment.Center))
                }

                thread.loadFailed -> {
                    ChatNotice(
                        "The conversation cannot be shown: the connection was lost.",
                        modifier = Modifier.padding(Spacing.L.dp),
                        error = true,
                    )
                }

                thread.isUntouched -> {
                    Welcome(state.name, Modifier.align(Alignment.Center))
                }

                else -> {
                    key(thread.id) { ThreadMessages(state, thread, actions) }
                }
            }
        }
        ThreadFooter(state, thread, actions)
    }
}

@Composable
private fun ThreadFooter(
    state: ChatState,
    thread: ChatThread,
    actions: ChatThreadActions,
) {
    Column(
        Modifier
            .fillMaxWidth()
            .imePadding()
            .padding(start = Spacing.L.dp, end = Spacing.L.dp, top = Spacing.XS.dp, bottom = Spacing.S.dp),
    ) {
        if (!state.modelReady && !thread.loading && !thread.loadFailed) {
            val notice = if (state.modelReadFailed) "The model settings could not be read." else NO_MODEL_TEXT
            ChatNotice(
                text = notice,
                error = state.modelReadFailed,
                openSettings = actions.onOpenSettings,
                modifier = Modifier.padding(bottom = Spacing.XS.dp),
            )
        }
        if (thread.keyNote && !thread.loading && !thread.loadFailed) {
            ChatNotice(state.keyNote, modifier = Modifier.padding(bottom = Spacing.XS.dp))
        }
        ChatComposer(state, thread, actions)
    }
}

/** What a new chat opens on: the logo, the day, and a greeting by the part of the day. */
@Composable
private fun Welcome(
    name: String,
    modifier: Modifier,
) {
    // Read when the welcome is drawn: a chat left open over midnight says the new day once it is opened again.
    val now = remember { LocalDateTime.now() }
    Column(
        modifier.padding(Spacing.L.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Spacing.S.dp),
    ) {
        Image(painterResource(R.drawable.chat_logo_mark), contentDescription = null, modifier = Modifier.size(chatLogo))
        Text(
            now.format(dayFormat),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(
            greeting(now.hour, name),
            modifier = Modifier.semantics { heading() },
            style = MaterialTheme.typography.titleLarge,
            fontWeight = FontWeight.Bold,
            textAlign = TextAlign.Center,
        )
    }
}

@Composable
private fun ThreadMessages(
    state: ChatState,
    thread: ChatThread,
    actions: ChatThreadActions,
) {
    val list = rememberLazyListState()
    val messages = thread.messages
    val reply = thread.reply.takeUnless { (it as? ChatReply.Failed)?.modelMissing == true && !state.modelReady }
    val typing = isTyping(state, messages)
    val newestRow = newestRow(state, reply, messages)
    var previousNewestRow by remember { mutableStateOf(newestRow) }
    SideEffect {
        // Override the previous row's key for the next layout only if the reader was at the newest end.
        val wasAtEnd = !list.canScrollBackward && !list.isScrollInProgress
        if (wasAtEnd && newestRow != null && newestRow != previousNewestRow) {
            list.requestScrollToItem(0)
        }
        previousNewestRow = newestRow
    }
    SelectionContainer {
        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            state = list,
            reverseLayout = true,
            verticalArrangement = Arrangement.spacedBy(Spacing.L.dp, Alignment.Top),
            contentPadding = PaddingValues(Spacing.L.dp),
        ) {
            if (state.deleteFailed) {
                item("delete") { ChatNotice("The conversation could not be deleted.", error = true) }
            }
            if (reply != null) {
                item("reply") { ReplyNotice(reply, state.modelReady, actions) }
            }
            if (typing) {
                item("typing") { TypingAnswer() }
            }
            // A row's first message is its identity: messages are only ever added at the end or grown.
            items(threadRows(messages).asReversed(), key = { row -> row.first }) { row ->
                ThreadRowItem(row, emphasized = isMoving(row, messages, state.answering))
            }
            // The list runs from the newest end: what comes last in it is the oldest, at the top of the thread.
            if (thread.continued) {
                item("continued") { ChatNotice(thread.continuedNote, icon = ChatIcons.phone) }
            }
        }
    }
}

/** The answer has started, but nothing of it is there yet: the person's message is still the newest line. */
private fun isTyping(
    state: ChatState,
    messages: List<ChatMessage>,
): Boolean = state.answering && messages.lastOrNull()?.role == ChatRole.USER

/** The key or index of the row at the newest end, so the list knows when something new came in. */
private fun newestRow(
    state: ChatState,
    reply: ChatReply?,
    messages: List<ChatMessage>,
): Any? =
    when {
        state.deleteFailed -> "delete"
        reply != null -> "reply"
        messages.isNotEmpty() -> messages.lastIndex
        else -> null
    }

@Composable
private fun ThreadRowItem(
    row: ThreadRow,
    emphasized: Boolean,
) {
    when (row) {
        is ThreadRow.Message -> ThreadMessage(row.message, emphasized)
        is ThreadRow.Tools -> ToolRun(row, emphasized)
    }
}

@Composable
private fun ThreadMessage(
    message: ChatMessage,
    emphasized: Boolean,
) {
    val scheme = MaterialTheme.colorScheme
    when (message.role) {
        ChatRole.USER -> {
            BoxWithConstraints(Modifier.fillMaxWidth(), contentAlignment = Alignment.CenterEnd) {
                Text(
                    message.text,
                    modifier = Modifier.widthIn(max = maxWidth * USER_BUBBLE_FRACTION).userBubble(),
                    style = MaterialTheme.typography.bodyLarge,
                    color = scheme.onPrimary,
                )
            }
        }

        ChatRole.ASSISTANT -> {
            Row(horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
                AssistantAvatar()
                Box(Modifier.weight(1f)) { MarkdownAnswer(message.text) }
            }
        }

        ChatRole.TOOL -> {
            ToolChip(message.text, Modifier.padding(start = answerIndent), busy = emphasized)
        }
    }
}

/** Tool lines in a row: while the answer is on the newest call, the line is that call; then the count of tools. */
@Composable
private fun ToolRun(
    row: ThreadRow.Tools,
    emphasized: Boolean,
) {
    var open by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.padding(start = answerIndent), verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp)) {
        // The chip is small, the touch target under it is not.
        Box(
            Modifier
                .heightIn(min = SmallControls.action)
                .toggleable(value = open, role = Role.Button, onValueChange = { open = it }),
            contentAlignment = Alignment.CenterStart,
        ) {
            ToolChip(
                if (emphasized) row.lines.last() else row.summary,
                busy = emphasized,
                trailing = if (open) ChatIcons.unfolded else ChatIcons.folded,
            )
        }
        if (open) {
            for (line in row.lines) ToolChip(line)
        }
    }
}

private val dayFormat = DateTimeFormatter.ofPattern("EEEE d MMMM")
private val answerIndent = chatAvatar + Spacing.S.dp
private const val USER_BUBBLE_FRACTION = 0.82f
