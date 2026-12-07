package cf.construct.mobile.android

import android.graphics.Bitmap
import android.graphics.Color
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.platform.app.InstrumentationRegistry
import cf.construct.mobile.core.keys.KEY_NOTE
import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.ConversationOrigin
import cf.construct.mobile.core.model.ConversationSummary
import cf.construct.mobile.feature.chat.ChatBarActions
import cf.construct.mobile.feature.chat.ChatHistoryButton
import cf.construct.mobile.feature.chat.ChatListActions
import cf.construct.mobile.feature.chat.ChatListScreen
import cf.construct.mobile.feature.chat.ChatState
import cf.construct.mobile.feature.chat.ChatThread
import cf.construct.mobile.feature.chat.ChatThreadActions
import cf.construct.mobile.feature.chat.ChatThreadScreen
import cf.construct.mobile.feature.settings.SettingsActions
import cf.construct.mobile.feature.settings.SettingsScreen
import cf.construct.mobile.feature.settings.SettingsState
import cf.construct.mobile.feature.settings.ThemeChoice
import cf.construct.mobile.feature.status.SyncState
import org.junit.Rule
import java.io.File
import java.time.LocalDate
import java.time.ZoneId
import kotlin.test.Test
import kotlin.test.assertEquals

private const val DRAW_MILLIS = 400L
private const val DRAW_TRIES = 20
private const val PAGE_MARGIN = 8
private const val HALF = 0.5f
private const val NOON = 12
private const val REMOVED = "This removes the conversation and its messages"
private const val CONTINUED_NOTE =
    "This chat was continued on the phone. The computer had newer messages in the original, " +
        "so this is a separate chat."

/**
 * The chat screens for a chat of the computer and one the computer forked: a message typed in the composer is sent,
 * Delete is there, the fork says it was continued, and the note about the key shows above the composer before the
 * first chat of the phone. A new chat greets the person, and the list of chats is in groups by day. A run that passes
 * `chatShots` also saves a picture of each state, in the light theme and in the dark one.
 */
class ChatContinueTest {
    @get:Rule
    val compose = createComposeRule()

    private val shooting = InstrumentationRegistry.getArguments().getString("chatShots") != null
    private var theme by mutableStateOf(ThemeChoice.SYSTEM)
    private val deleted = mutableListOf<String>()
    private var newChats = 0
    private var histories = 0
    private val sent = mutableListOf<String>()
    private var draft by mutableStateOf("")
    private val actions =
        ChatThreadActions(
            onChangeDraft = { draft = it },
            onSend = {
                sent += it
                draft = ""
            },
            onStop = {},
            onRetry = {},
            onOpenSettings = {},
        )
    private val asked =
        listOf(
            ChatMessage(ChatRole.USER, "What do you know about me?"),
            ChatMessage(ChatRole.TOOL, "Looked up your profile"),
            ChatMessage(ChatRole.ASSISTANT, "You are a mobile developer who prefers short answers."),
        )
    private val ready = ChatState(modelReady = true, modelName = "demo-model-1", listLoading = false)

    /** Every chat screen is a page of the tabs: the app's frame draws it below the status bar. */
    private fun showScreen(screen: @Composable () -> Unit) {
        compose.setContent {
            ConstructTheme(theme) {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    Box(Modifier.statusBarsPadding()) { screen() }
                }
            }
        }
    }

    /** The chat as the frame shows it: the bar of the chat over the thread. */
    private fun showThread(
        thread: ChatThread,
        state: ChatState = ready,
    ) = showScreen {
        val shown = state.copy(draft = draft, thread = thread)
        Column {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                ChatHistoryButton { histories++ }
                Row {
                    ChatBarActions(shown, onNew = { newChats++ }, onDelete = { deleted += it })
                }
            }
            ChatThreadScreen(shown, actions)
        }
    }

    private fun showList(
        state: ChatState,
        onNew: () -> Unit = {},
    ) = showScreen { ChatListScreen(state, ChatListActions(onNew, {}, {})) }

    /** What the chat page shows: it is one content, so a test moves from one state to the next by setting this. */
    private var page by mutableStateOf(ChatState())

    /** The chat as the app draws it: the bar of the chat above, the tabs below, the thread or the list between. */
    private fun showPage() =
        compose.setContent {
            ConstructTheme(theme) {
                val shown = page.copy(draft = draft)
                val inHistory = shown.historyOpen
                AppFrame(
                    sync = SyncState(),
                    onTryAgain = {},
                    selected = Page.Chat,
                    onSelect = {},
                    hasActions = true,
                    onPageBack = {}.takeIf { inHistory },
                    pageTitle = "History".takeIf { inHistory },
                    pageLeading = { if (!inHistory) ChatHistoryButton {} },
                    pageActions = { ChatBarActions(shown, onNew = {}, onDelete = {}) },
                    computerContent = { _, _ -> },
                ) { _, _ ->
                    if (inHistory) {
                        ChatListScreen(
                            shown,
                            ChatListActions({}, {}, {}),
                        )
                    } else {
                        ChatThreadScreen(shown, actions)
                    }
                }
            }
        }

    private fun showState(state: ChatState) {
        compose.runOnIdle { page = state }
        compose.waitForIdle()
    }

    private fun hasOrigin(label: String) = SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, label)

    /** The chat time of [daysAgo] days back, at noon of that day where the phone is. */
    private fun daysAgo(daysAgo: Long) =
        LocalDate
            .now()
            .minusDays(daysAgo)
            .atTime(NOON, 0)
            .atZone(ZoneId.systemDefault())
            .toInstant()
            .toString()

    private fun write(text: String) {
        compose.onNodeWithContentDescription("Ask Construct").performTextInput(text)
        compose.onNodeWithContentDescription("Send").performClick()
    }

    private fun confirmDelete(removed: String) {
        compose.onNodeWithContentDescription("Conversation options").performClick()
        compose.onNodeWithText("Delete").performClick()
        compose.onNodeWithText("Delete this conversation?").assertIsDisplayed()
        compose.onNodeWithText(removed).assertIsDisplayed()
    }

    private fun pressDelete() {
        compose.onNode(hasText("Delete") and hasAnyAncestor(isDialog())).performClick()
    }

    @Test
    fun aChatOfTheComputerHasTheComposerAndIsDeletedFromBothSides() {
        showThread(ChatThread("c1", "What do you know about me?", ConversationOrigin.COMPUTER, asked, keyNote = true))

        compose.onNodeWithContentDescription("Ask Construct").assertIsDisplayed()
        compose.onNodeWithText("This chat was started on a computer and is read-only.").assertDoesNotExist()
        compose.onNodeWithText(KEY_NOTE).assertIsDisplayed()
        shot("chat-computer-thread")

        confirmDelete("$REMOVED from the phone and, at the next sync, from the computer.")
        shot("chat-computer-delete")
        pressDelete()
        assertEquals(listOf("c1"), deleted)
    }

    @Test
    fun aMessageTypedInAChatOfTheComputerIsSent() {
        showThread(ChatThread("c1", "What do you know about me?", ConversationOrigin.COMPUTER, asked))

        write("Carry on from the phone")

        assertEquals(listOf("Carry on from the phone"), sent)
        assertEquals("", draft)
    }

    @Test
    fun aMessageTypedInAChatTheComputerForkedIsSent() {
        showThread(ChatThread("c3", "Plan my week", ConversationOrigin.CONTINUED, asked))

        write("Add the rain jacket")

        assertEquals(listOf("Add the rain jacket"), sent)
    }

    @Test
    fun aChatTheComputerForkedSaysSoAndIsDeletedFromBothSides() {
        val thread = ChatThread("c3", "Plan my week", ConversationOrigin.CONTINUED, asked)
        showThread(thread)

        compose.onNodeWithText(CONTINUED_NOTE).assertIsDisplayed()
        compose.onNodeWithContentDescription("Ask Construct").assertIsDisplayed()
        shot("chat-continued")

        confirmDelete("$REMOVED from the phone and, at the next sync, from the computer.")
        pressDelete()
        assertEquals(listOf("c3"), deleted)
    }

    @Test
    fun aChatOfThePhoneKeepsItsShortDeleteWarningAndSaysNothingAboutAFork() {
        showThread(ChatThread("p1", "Hello", ConversationOrigin.PHONE, asked.take(1)))

        compose.onNodeWithText(CONTINUED_NOTE).assertDoesNotExist()
        confirmDelete("$REMOVED.")
        pressDelete()
        assertEquals(listOf("p1"), deleted)
    }

    @Test
    fun theNoteAboutTheKeyShowsInANewChatOnlyBeforeTheFirstChatOfThePhone() {
        showThread(ChatThread(keyNote = true))

        compose.onNodeWithText("Ask Construct…").assertIsDisplayed()
        compose.onNodeWithText(KEY_NOTE).assertIsDisplayed()
        shot("chat-new-key-note")
    }

    @Test
    fun aNewChatAfterTheFirstOneHasNoNote() {
        showThread(ChatThread())

        compose.onNodeWithText("Ask Construct…").assertIsDisplayed()
        compose.onNodeWithText(KEY_NOTE).assertDoesNotExist()
    }

    @Test
    fun aNewChatGreetsThePersonByTheirNameAndHasNoExamplesAndNoModelLine() {
        showThread(ChatThread(), ready.copy(name = "John"))

        compose.onNode(hasText("Good ", substring = true) and hasText(", John", substring = true)).assertIsDisplayed()
        compose.onNodeWithText("What can I help with?").assertDoesNotExist()
        compose.onNode(hasText("Model:", substring = true)).assertDoesNotExist()
        shot("chat-new")
    }

    @Test
    fun aNewChatWithNoNameGreetsWithTheDayPartAlone() {
        showThread(ChatThread())

        compose.onNode(hasText("Good ", substring = true) and !hasText(",", substring = true)).assertIsDisplayed()
    }

    @Test
    fun theBarOverAChatOpensTheHistoryAndStartsANewChat() {
        showThread(ChatThread())

        compose.onNodeWithContentDescription("History").performClick()
        compose.onNodeWithContentDescription("New chat").performClick()

        assertEquals(1, histories)
        assertEquals(1, newChats)
    }

    @Test
    fun aNewChatHasNoDeleteInTheBar() {
        showThread(ChatThread())

        compose.onNodeWithContentDescription("Conversation options").assertDoesNotExist()
        compose.onNodeWithContentDescription("New chat").assertIsEnabled()
    }

    @Test
    fun aRunningAnswerKeepsTheBarFromStartingAnotherChat() {
        showThread(ChatThread("p1", "Hello", ConversationOrigin.PHONE, asked.take(1)), ready.copy(answering = true))

        compose.onNodeWithContentDescription("New chat").assertIsNotEnabled()
        compose.onNodeWithContentDescription("Conversation options").assertIsNotEnabled()
        compose.onNodeWithContentDescription("Stop").assertIsDisplayed()
        compose.onNodeWithContentDescription("Construct is typing").assertIsDisplayed()
    }

    @Test
    fun aSavedChatShowsNoStopAndNoTypingDotsWhenNoAnswerRuns() {
        showThread(ChatThread("c1", "What do you know about me?", ConversationOrigin.COMPUTER, asked))

        compose.onNodeWithContentDescription("Stop").assertDoesNotExist()
        compose.onNodeWithContentDescription("Construct is typing").assertDoesNotExist()
        compose.onNodeWithContentDescription("Send").assertIsNotEnabled()
        shot("chat-answered")
    }

    @Test
    fun theListWithNoChatsShowsTheNoteAboutTheKey() {
        showList(ready)

        compose.onNodeWithText("No chats yet").assertIsDisplayed()
        compose.onNodeWithText(KEY_NOTE).assertIsDisplayed()
        shot("chat-empty-key-note")
    }

    @Test
    fun theListMarksAChatTheComputerForkedAsContinuedForAScreenReaderOnly() {
        val chats =
            listOf(
                ConversationSummary("c3", "Plan my week", "2026-01-02T18:30:00Z", ConversationOrigin.CONTINUED),
                ConversationSummary("c2", "Plan my week", "2026-01-01T18:30:00Z", ConversationOrigin.COMPUTER),
            )
        showList(ready.copy(conversations = chats))

        compose.onNode(hasOrigin("Continued")).assertIsDisplayed()
        compose.onNode(hasOrigin("Desktop")).assertIsDisplayed()
        compose.onNodeWithText("Continued").assertDoesNotExist()
        compose.onNodeWithText("Desktop").assertDoesNotExist()
        compose.onNodeWithText(KEY_NOTE).assertDoesNotExist()
        shot("chat-list-continued")
    }

    @Test
    fun theListGroupsTheChatsByDayAndOffersANewChat() {
        val chats =
            listOf(
                ConversationSummary("a", "Today's chat", daysAgo(0)),
                ConversationSummary("b", "Yesterday's chat", daysAgo(1)),
                ConversationSummary("c", "This week's chat", daysAgo(3)),
                ConversationSummary("d", "Old chat", daysAgo(30)),
            )
        var started = 0
        showList(ready.copy(conversations = chats), onNew = { started++ })

        // A row's day reads "Today" or "Yesterday" too, so the header is the one that is a heading.
        val heading = SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading)
        for (header in listOf("Today", "Yesterday", "Previous 7 days", "Earlier")) {
            compose.onNode(hasText(header) and heading).assertIsDisplayed()
        }
        shot("chat-list-groups")

        compose.onNodeWithText("New chat").performClick()
        assertEquals(1, started)
    }

    @Test
    fun theListNamesTheChatThatIsBeingAnsweredAndOffersNoNewChat() {
        val chats = listOf(ConversationSummary("a", "Today's chat", daysAgo(0)))
        showList(ready.copy(conversations = chats, thread = ChatThread(id = "a"), answering = true))

        compose.onNodeWithText("Answering").assertIsDisplayed()
        compose.onNodeWithText("New chat").assertDoesNotExist()
    }

    @Test
    fun theChatPageShowsEachStateOfTheDesignInTheFrame() {
        val asked = ChatMessage(ChatRole.USER, "What did I work on last week?")
        val read = ChatMessage(ChatRole.TOOL, "Read dashboard-numbers")
        val answer = ChatMessage(ChatRole.ASSISTANT, "Last week you spent 14 h 30 min in sessions.")
        val phoneChat = ChatThread("a", asked.text, ConversationOrigin.PHONE, listOf(asked, read, answer))
        val chats =
            listOf(
                summary("a", asked.text, 1, "Last week you spent 14 h 30 min in sessions"),
                summary("b", "Summarize my Claude Code sessions", 3, "On Tuesday you had 3 sessions"),
                summary("c", "Draft the Q1 roadmap update", 4, "Here is a first draft of the update"),
                summary("d", "Notes from the design review", 9, "The review agreed on the new sidebar"),
            )
        showPage()

        showState(ready.copy(name = "John", thread = ChatThread()))
        compose.onNodeWithContentDescription("History").assertIsDisplayed()
        compose.onNodeWithContentDescription("New chat").assertIsDisplayed()
        shot("page-1-new")

        showState(ready.copy(historyOpen = true, conversations = chats))
        compose.onNodeWithText("Previous 7 days").assertIsDisplayed()
        shot("page-2-list")

        showState(ready.copy(thread = phoneChat))
        compose.onNodeWithText(answer.text).assertIsDisplayed()
        shot("page-3-thread")

        showState(ready.copy(thread = phoneChat.copy(messages = listOf(asked)), answering = true))
        compose.onNodeWithContentDescription("Construct is typing").assertIsDisplayed()
        shot("page-4-answering")
    }

    private fun summary(
        id: String,
        title: String,
        daysAgo: Long,
        preview: String,
    ) = ConversationSummary(id, title, daysAgo(daysAgo), ConversationOrigin.PHONE, preview)

    @Test
    fun theModelSetupShowsTheNoteAboutTheKey() {
        showScreen {
            SettingsScreen(SettingsState(loading = false), SettingsActions({ _, _ -> }, {}, {}, {}, {}))
        }
        // The model setup is a page one step below the Settings list.
        compose.onNodeWithText("Model").performClick()

        compose.onNodeWithText(KEY_NOTE).assertIsDisplayed()
        shot("settings-key-note")
    }

    /** The state as drawn now, saved once for each theme; the theme the test runs in is put back after. */
    private fun shot(name: String) {
        if (!shooting) return
        for (choice in listOf(ThemeChoice.LIGHT, ThemeChoice.DARK)) {
            compose.runOnIdle { theme = choice }
            save("${choice.name.lowercase()}-$name", dark = choice == ThemeChoice.DARK)
        }
        compose.runOnIdle { theme = ThemeChoice.SYSTEM }
    }

    /**
     * Saves a picture of the screen once it is drawn in the theme asked for: a frame comes a while after the theme is
     * set, and a screen with a running animation is never idle, so the picture is checked by the page's own colour.
     */
    private fun save(
        file: String,
        dark: Boolean,
    ) {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val folder =
            File(checkNotNull(instrumentation.targetContext.getExternalFilesDir(null)), "chat-shots").apply { mkdirs() }
        repeat(DRAW_TRIES) {
            compose.waitForIdle()
            Thread.sleep(DRAW_MILLIS)
            val bitmap = checkNotNull(instrumentation.uiAutomation.takeScreenshot())
            try {
                // The page's margin, clear of the bars: its colour is the theme's background.
                val drawnDark = Color.luminance(bitmap.getPixel(PAGE_MARGIN, bitmap.height / 2)) < HALF
                if (drawnDark == dark) {
                    File(folder, "$file.png").outputStream().use {
                        check(bitmap.compress(Bitmap.CompressFormat.PNG, 100, it))
                    }
                    return
                }
            } finally {
                bitmap.recycle()
            }
        }
        error("The screen was never drawn in the theme of $file")
    }
}
