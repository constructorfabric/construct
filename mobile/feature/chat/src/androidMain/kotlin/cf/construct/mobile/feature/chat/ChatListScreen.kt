package cf.construct.mobile.feature.chat

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CornerSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.shape.ZeroCornerSize
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Design
import cf.construct.mobile.core.designsystem.SmallControls
import cf.construct.mobile.core.designsystem.Spacing
import cf.construct.mobile.core.model.ConversationOrigin
import cf.construct.mobile.core.model.ConversationSummary

@Composable
fun ChatListScreen(
    state: ChatState,
    actions: ChatListActions,
    modifier: Modifier = Modifier,
) {
    Box(modifier.fillMaxSize()) {
        when {
            state.listLoading -> {
                ChatLoading("Loading conversations", Modifier.align(Alignment.Center))
            }

            state.listFailed -> {
                ChatNotice(
                    "The conversations could not be loaded.",
                    modifier = Modifier.padding(Spacing.L.dp),
                    error = true,
                    retry = actions.onRefresh,
                )
            }

            state.conversations.isEmpty() -> {
                EmptyChats(state.keyNote, actions.onNew, Modifier.align(Alignment.Center))
            }

            else -> {
                ConversationList(state, actions)
            }
        }
    }
}

@Composable
private fun ConversationList(
    state: ChatState,
    actions: ChatListActions,
) {
    val groups = remember(state.conversations) { historyGroups(state.conversations) }
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize()) {
            if (state.deleteFailed) {
                ChatNotice(
                    "The conversations could not be deleted.",
                    modifier = Modifier.padding(horizontal = Spacing.L.dp, vertical = Spacing.S.dp),
                    error = true,
                )
            }
            LazyColumn(
                modifier = Modifier.weight(1f),
                contentPadding =
                    PaddingValues(start = Spacing.L.dp, end = Spacing.L.dp, bottom = chatFabClearance),
            ) {
                for ((group, chats) in groups) {
                    item(key = "group-${group.name}") { GroupHeader(group.label) }
                    // One card a group, drawn a row at a time so a long history is not all made at once.
                    itemsIndexed(chats, key = { _, summary -> summary.id }) { index, summary ->
                        val active = state.thread.id == summary.id
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .clip(cardShape(first = index == 0, last = index == chats.lastIndex))
                                .background(MaterialTheme.colorScheme.surface),
                        ) {
                            if (index > 0) {
                                HorizontalDivider(
                                    Modifier.padding(horizontal = Spacing.L.dp),
                                    color = MaterialTheme.colorScheme.outlineVariant,
                                )
                            }
                            ConversationRow(
                                summary = summary,
                                answering = state.answering && active,
                                enabled = !state.deleting && (!state.answering || active),
                                onClick = { actions.onOpen(summary) },
                            )
                        }
                    }
                }
            }
        }
        if (!state.answering && !state.deleting) {
            ExtendedFloatingActionButton(
                onClick = actions.onNew,
                modifier = Modifier.align(Alignment.BottomEnd).padding(Spacing.L.dp),
                shape = MaterialTheme.shapes.large,
                containerColor = MaterialTheme.colorScheme.primary,
                contentColor = MaterialTheme.colorScheme.onPrimary,
                icon = { Icon(ChatIcons.compose, contentDescription = null) },
                text = { Text("New chat", fontWeight = FontWeight.SemiBold) },
            )
        }
    }
}

@Composable
private fun GroupHeader(label: String) {
    Text(
        label,
        modifier =
            Modifier
                .fillMaxWidth()
                .padding(start = Spacing.XS.dp, top = Spacing.L.dp, bottom = Spacing.S.dp)
                .semantics { heading() },
        style = MaterialTheme.typography.bodyMedium,
        fontWeight = FontWeight.SemiBold,
        color = MaterialTheme.colorScheme.primary,
    )
}

private fun cardShape(
    first: Boolean,
    last: Boolean,
): RoundedCornerShape {
    val top = if (first) CornerSize(Design.radius) else ZeroCornerSize
    val bottom = if (last) CornerSize(Design.radius) else ZeroCornerSize
    return RoundedCornerShape(topStart = top, topEnd = top, bottomEnd = bottom, bottomStart = bottom)
}

@Composable
private fun ConversationRow(
    summary: ConversationSummary,
    answering: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    val type = MaterialTheme.typography
    val origin = originLabel(summary.origin)
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(enabled = enabled, onClick = onClick)
            // Where the chat was started is not drawn, but a screen reader still says it.
            .semantics { stateDescription = origin }
            .padding(horizontal = Spacing.L.dp, vertical = Spacing.M.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                summary.title.ifBlank { "Untitled" },
                style = type.bodyLarge,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (answering) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Spacing.XS.dp),
                ) {
                    CircularProgressIndicator(Modifier.size(SmallControls.icon), strokeWidth = chatStroke)
                    Text("Answering", style = type.bodyMedium, fontWeight = FontWeight.SemiBold)
                }
            } else {
                Text(
                    summary.preview.replace('\n', ' '),
                    style = type.bodyMedium,
                    color = scheme.onSurfaceVariant,
                    maxLines = PREVIEW_LINES,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Text(chatDate(summary.time), style = type.bodyMedium, color = scheme.onSurfaceVariant)
    }
}

private fun originLabel(origin: ConversationOrigin): String =
    when (origin) {
        ConversationOrigin.PHONE -> "This phone"
        ConversationOrigin.COMPUTER -> "Desktop"
        ConversationOrigin.CONTINUED -> "Continued"
    }

@Composable
private fun EmptyChats(
    keyNote: String,
    onNew: () -> Unit,
    modifier: Modifier,
) {
    Column(
        modifier.padding(Spacing.L.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Spacing.M.dp),
    ) {
        Icon(ChatIcons.message, null, Modifier.size(chatEmptyIcon), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Text("No chats yet", style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
        Text(
            "Start a conversation here and it will show up in this list.",
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyMedium,
            textAlign = TextAlign.Center,
        )
        ChatNotice(keyNote)
        OutlinedButton(onClick = onNew, modifier = Modifier.heightIn(min = SmallControls.action)) {
            Icon(ChatIcons.compose, null, Modifier.size(SmallControls.icon))
            Text("New chat", Modifier.padding(start = Spacing.S.dp))
        }
    }
}

private const val PREVIEW_LINES = 2
