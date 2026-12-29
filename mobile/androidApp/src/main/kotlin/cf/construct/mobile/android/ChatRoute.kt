package cf.construct.mobile.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.keys.ModelSettingsStore
import cf.construct.mobile.feature.chat.ChatBarActions
import cf.construct.mobile.feature.chat.ChatHistoryButton
import cf.construct.mobile.feature.chat.ChatHolder
import cf.construct.mobile.feature.chat.ChatListActions
import cf.construct.mobile.feature.chat.ChatListScreen
import cf.construct.mobile.feature.chat.ChatThreadActions
import cf.construct.mobile.feature.chat.ChatThreadScreen
import cf.construct.mobile.feature.status.SyncState
import cf.construct.mobile.feature.suggestions.SuggestionActions
import cf.construct.mobile.feature.suggestions.SuggestionsButton
import cf.construct.mobile.feature.suggestions.SuggestionsScreen

@Suppress("LongMethod")
@Composable
internal fun ChatRoute(
    chat: ChatViewModel,
    suggestions: SuggestionsViewModel,
    sync: SyncState,
    onTryAgain: () -> Unit,
    computerContent: @Composable (ComputerPage, (ComputerPage) -> Unit) -> Unit,
    badges: Map<Page, Int> = emptyMap(),
    onPage: (Page) -> Unit = {},
    otherPage: @Composable (page: Page, openComputer: () -> Unit, openPage: (Page) -> Unit) -> Unit,
) {
    var selected by rememberSaveable { mutableStateOf(Page.Chat) }
    var fromChat by rememberSaveable { mutableStateOf(false) }
    val state by chat.holder.state.collectAsState()
    // The page is reported at the moment it is chosen, not when the new page has been composed: the Glasshouse page
    // takes seconds to compose on a slow phone, and a shake in between must still know where the person is.
    val select = { page: Page ->
        selected = page
        onPage(page)
    }
    val openSettings = {
        fromChat = true
        select(Page.Settings)
    }
    val openPage = { page: Page ->
        fromChat = false
        select(page)
    }
    val actions =
        remember(chat) {
            ChatThreadActions(
                onChangeDraft = chat.holder::changeDraft,
                onSend = chat.holder::send,
                onStop = chat.holder::stop,
                onRetry = chat.holder::retry,
                onOpenSettings = openSettings,
            )
        }
    BackHandler(enabled = selected == Page.Settings && fromChat) {
        fromChat = false
        select(Page.Chat)
    }
    // A page restored after a turn of the screen is reported too.
    onPage(selected)
    val onChat = selected == Page.Chat
    // The list of chats and the suggestions are one step down from the chat: Back goes to the chat. A card of a
    // suggestion is one more step down: Back goes to the list.
    val inHistory = onChat && state.historyOpen
    BackHandler(enabled = inHistory, onBack = chat.holder::closeHistory)
    val suggested = rememberSuggestionsPage(suggestions, onChat, inHistory)

    AppFrame(
        sync = sync,
        onTryAgain = onTryAgain,
        selected = selected,
        onSelect = openPage,
        hasActions = onChat,
        onPageBack = if (inHistory) chat.holder::closeHistory else suggested.back.takeIf { suggested.open },
        pageTitle = if (inHistory) "History" else "Suggestions".takeIf { suggested.open },
        pageLeading = {
            if (onChat && !inHistory && !suggested.open) {
                ChatHistoryButton(chat.holder::openHistory)
                SuggestionsButton(suggested.state.newCount, suggested.show)
            }
        },
        pageActions = {
            if (onChat && !suggested.open) ChatBarActions(state, chat.holder::newChat, chat.holder::delete)
        },
        badges = badges,
        computerContent = computerContent,
    ) { page, openComputer ->
        if (page == Page.Chat) {
            // The tabs below already keep the page off the navigation bar: what it pads for the keyboard is only
            // the part of the keyboard that is over the page.
            Box(Modifier.fillMaxSize().consumeWindowInsets(WindowInsets.navigationBars)) {
                ChatPage(chat, suggestions, suggested, actions)
            }
        } else {
            otherPage(page, openComputer, openPage)
        }
    }
}

/** What the Chat tab shows: the suggestions when open, else the list of chats or the chat itself. */
@Composable
private fun ChatPage(
    chat: ChatViewModel,
    suggestions: SuggestionsViewModel,
    suggested: SuggestionsPage,
    actions: ChatThreadActions,
) {
    val state by chat.holder.state.collectAsState()
    when {
        suggested.open -> {
            SuggestionsScreen(
                suggested.state,
                onRefresh = suggestions.holder::refresh,
                onGroup = suggestions.holder::showGroup,
                onOpen = suggestions.holder::open,
                actions =
                    SuggestionActions(
                        onRun = suggestions.holder::run,
                        onClose = suggestions.holder::close,
                        onDismiss = suggestions.holder::dismiss,
                        onWords = suggestions.holder::edit,
                        onSend = suggestions.holder::sendWords,
                    ),
                steps = suggested.steps,
            )
        }

        state.historyOpen -> {
            ChatListScreen(state, chat.listActions)
        }

        else -> {
            ChatThreadScreen(state, actions)
        }
    }
}

internal class ChatViewModel(
    construct: Construct,
    settings: ModelSettingsStore,
) : ViewModel() {
    val holder = ChatHolder(construct, settings, viewModelScope)
    val listActions =
        ChatListActions(
            onNew = holder::newChat,
            onOpen = holder::open,
            onRefresh = holder::refresh,
        )
}
