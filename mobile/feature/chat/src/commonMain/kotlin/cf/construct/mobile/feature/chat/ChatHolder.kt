package cf.construct.mobile.feature.chat

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.keys.ModelSettingsException
import cf.construct.mobile.core.keys.ModelSettingsStore
import cf.construct.mobile.core.model.ChatEvent
import cf.construct.mobile.core.model.ChatInput
import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.ConversationSummary
import cf.construct.mobile.core.model.DELETE_ALL_CONVERSATIONS
import cf.construct.mobile.core.model.Outcome
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A chat session. Call its actions on the main thread, where its scope also runs. */
@Suppress("TooManyFunctions")
class ChatHolder(
    private val construct: Construct,
    private val settings: ModelSettingsStore,
    private val scope: CoroutineScope,
    private val storageDispatcher: CoroutineDispatcher = Dispatchers.Default,
) {
    private val mutable = MutableStateFlow(ChatState())
    val state = mutable.asStateFlow()
    private var listRead: Job? = null
    private var threadRead: Job? = null
    private var modelRead: Job? = null
    private var settingsRevision = 0L
    private var sendSettingsRevision = 0L
    private var sendJob: Job? = null
    private var attempt: ChatInput? = null
    private var retryText = ""
    private var started = false
    private var appendedUserTurn = false
    private var messagesAtSend = emptyList<ChatMessage>()

    /** Called when the copy holds something new for the computer: a message, an answer or a deleted chat. */
    var onActed: () -> Unit = {}

    init {
        scope.launch(start = CoroutineStart.UNDISPATCHED) { construct.chatEvents.collect(::onEvent) }
        // A sync changes the list under a page that is open: the list is read again on each signal. The first
        // signal comes at once, and is the read that cannot miss a change made while the first read ran.
        scope.launch {
            construct.conversationChanges.collect {
                refreshList()
                readOpenThread { shown, saved -> saved.size > shown.size && saved.subList(0, shown.size) == shown }
            }
        }
        // The greeting of a new chat calls the person by the name in the profile; a failed read keeps the last name.
        scope.launch {
            construct.memoryFacts.collect { result ->
                if (result is Outcome.Ok) mutable.update { it.copy(name = result.value.firstName()) }
            }
        }
        refresh()
    }

    fun refresh() {
        refreshList()
        readModelSettings()
    }

    /** Refresh the model after Settings commits a change. */
    fun refreshModel() {
        settingsRevision++
        readModelSettings()
    }

    private fun readModelSettings() {
        modelRead?.cancel()
        modelRead =
            scope.launch {
                try {
                    val model = withContext(storageDispatcher) { settings.read() }
                    mutable.update {
                        it.copy(
                            modelName = model.model,
                            modelReady = model.address.isNotBlank() && model.model.isNotBlank() && model.keyIsSet,
                            modelReadFailed = false,
                        )
                    }
                } catch (_: ModelSettingsException) {
                    mutable.update { it.copy(modelName = "", modelReady = false, modelReadFailed = true) }
                }
            }
    }

    fun newChat() {
        if (state.value.answering || state.value.deleting) return
        show(ChatThread(keyNote = !state.value.hasWrittenOnPhone))
    }

    /**
     * Starts a new chat about the thing named [about], with "About “[about]”: " in the message box for the person
     * to finish: Ask Construct on a thing's page. Like [newChat] it does nothing while an answer runs or chats are
     * deleted.
     */
    fun ask(about: String) {
        if (state.value.answering || state.value.deleting) return
        newChat()
        changeDraft("About “$about”: ")
    }

    /** Opens the list of chats, read again as it opens. */
    fun openHistory() {
        mutable.update { it.copy(historyOpen = true, deleteFailed = false) }
        refreshList()
    }

    fun closeHistory() {
        mutable.update { it.copy(historyOpen = false, deleteFailed = false) }
    }

    fun open(summary: ConversationSummary) {
        val current = state.value
        if (current.deleting) return
        if (current.thread.id == summary.id && !current.thread.loadFailed) {
            closeHistory()
            readOpenThread { _, saved -> saved.isNotEmpty() }
        } else if (!current.answering) {
            loadThread(summary)
        }
    }

    private fun loadThread(summary: ConversationSummary) {
        show(
            ChatThread(
                summary.id,
                summary.title,
                summary.origin,
                loading = true,
                keyNote = !state.value.hasWrittenOnPhone,
            ),
        )
        threadRead =
            scope.launch {
                when (val result = construct.getConversation(summary.id)) {
                    is Outcome.Ok -> updateThread { it.copy(loading = false, messages = result.value) }
                    is Outcome.Failed -> updateThread { it.copy(loading = false, loadFailed = true) }
                }
            }
    }

    /**
     * Reads the chat on the page again and shows it when [takes] agrees: the computer may have gone on in it. A sync
     * only ever adds lines under the person's eyes; the chat is shown as it is saved when they choose it in the list.
     * A chat that is being answered, or that ended with a notice about its answer, is left as it is.
     */
    private fun readOpenThread(takes: (shown: List<ChatMessage>, saved: List<ChatMessage>) -> Boolean) {
        val thread = state.value.thread
        if (thread.id.isEmpty() || !state.value.canTakeSaved(thread)) return
        threadRead?.cancel()
        threadRead =
            scope.launch {
                val saved = (construct.getConversation(thread.id) as? Outcome.Ok)?.value ?: return@launch
                mutable.update {
                    if (it.canTakeSaved(thread) && takes(thread.messages, saved)) {
                        it.copy(thread = it.thread.copy(messages = saved))
                    } else {
                        it
                    }
                }
            }
    }

    fun changeDraft(text: String) {
        mutable.update { it.copy(draft = text) }
    }

    fun send(text: String = state.value.draft) {
        val current = state.value
        val thread = current.thread
        val message = text.trim()
        if (message.isEmpty() || !current.canSend(thread)) return

        val request = ChatInput(thread.id, message)
        attempt = request
        retryText = message
        started = false
        // The core reuses a matching unanswered user turn, including when tools ran after it.
        val lastTurn = thread.messages.lastOrNull { it.role != ChatRole.TOOL }
        appendedUserTurn = lastTurn?.role != ChatRole.USER || lastTurn.text != message
        val messages = if (appendedUserTurn) thread.messages + ChatMessage(ChatRole.USER, message) else thread.messages
        messagesAtSend = messages
        mutable.update {
            it.copy(
                draft = if (text == it.draft) "" else it.draft,
                answering = true,
                thread = thread.copy(messages = messages, reply = null),
            )
        }
        sendJob =
            scope.launch {
                sendSettingsRevision = settingsRevision
                val result = construct.sendMessage(request)
                if (attempt === request && result is Outcome.Failed) finish(ChatReply.Failed(result.error))
            }
    }

    fun stop() {
        val request = attempt ?: return
        if (state.value.stopping) return
        mutable.update { it.copy(stopping = true) }
        scope.launch {
            sendJob?.join()
            if (attempt === request) construct.stopAnswer()
        }
    }

    fun retry() {
        if (state.value.thread.reply != null) send(retryText)
    }

    fun delete(which: String) {
        val current = state.value
        if (current.answering || current.deleting) return
        val canDelete =
            if (which == DELETE_ALL_CONVERSATIONS) {
                current.hasPhoneChat
            } else {
                current.thread.id == which && which.isNotEmpty()
            }
        if (!canDelete) return
        mutable.update { it.copy(deleting = true, deleteFailed = false) }
        scope.launch {
            when (construct.deleteConversation(which)) {
                is Outcome.Ok -> {
                    listRead?.cancel()
                    threadRead?.cancel()
                    mutable.update { it.copy(thread = ChatThread(keyNote = true), draft = "") }
                    loadList()
                    mutable.update { it.copy(deleting = false) }
                    onActed()
                }

                is Outcome.Failed -> {
                    mutable.update { it.copy(deleting = false, deleteFailed = true) }
                }
            }
        }
    }

    private fun show(thread: ChatThread) {
        threadRead?.cancel()
        retryText = ""
        mutable.update { it.copy(thread = thread, historyOpen = false, draft = "", deleteFailed = false) }
    }

    private fun refreshList() {
        listRead?.cancel()
        listRead = scope.launch { loadList() }
    }

    private suspend fun loadList() {
        when (val result = construct.listConversations()) {
            is Outcome.Ok -> {
                mutable.update {
                    val listed = it.copy(conversations = result.value, listLoading = false, listFailed = false)
                    // The note about the key is set when a chat opens; a new chat nobody wrote in follows the list.
                    if (listed.thread.isUntouched && !listed.answering) {
                        listed.copy(thread = listed.thread.copy(keyNote = !listed.hasWrittenOnPhone))
                    } else {
                        listed
                    }
                }
            }

            is Outcome.Failed -> {
                mutable.update { it.copy(listLoading = false, listFailed = true) }
            }
        }
    }

    private suspend fun onEvent(event: ChatEvent) {
        val request = attempt ?: return
        when (event) {
            is ChatEvent.Start -> {
                started = true
                updateThread { it.copy(id = event.conversation, title = it.title.ifEmpty { retryText }) }
                refreshList()
                onActed()
            }

            is ChatEvent.Delta -> {
                updateThread { it.copy(messages = it.messages.withDelta(event.text)) }
            }

            is ChatEvent.Tool -> {
                updateThread { it.copy(messages = it.messages + ChatMessage(ChatRole.TOOL, event.line)) }
            }

            is ChatEvent.Done -> {
                finish(if (event.stopped) ChatReply.Stopped else null)
            }

            is ChatEvent.Error -> {
                val messages = if (event.reason == "cannot save" && started) savedMessages() else null
                if (attempt === request) finish(ChatReply.Failed(event.reason), messages)
            }
        }
    }

    private suspend fun savedMessages(): List<ChatMessage> {
        // Start confirms the user turn. Keep it and the earlier history if the copy cannot be read.
        val beforeAnswer = messagesAtSend
        val id = state.value.thread.id
        if (id.isEmpty()) return beforeAnswer
        return when (val saved = construct.getConversation(id)) {
            is Outcome.Ok -> saved.value
            is Outcome.Failed -> beforeAnswer
        }
    }

    private fun finish(
        reply: ChatReply?,
        savedMessages: List<ChatMessage>? = null,
    ) {
        val discardOptimisticTurn = !started && appendedUserTurn
        val missingFromCurrentSettings =
            (reply as? ChatReply.Failed)?.modelMissing == true && sendSettingsRevision == settingsRevision
        if (missingFromCurrentSettings) modelRead?.cancel()
        attempt = null
        messagesAtSend = emptyList()
        mutable.update { current ->
            current.copy(
                answering = false,
                stopping = false,
                modelReady = current.modelReady && !missingFromCurrentSettings,
                thread =
                    current.thread.copy(
                        messages =
                            when {
                                savedMessages != null -> savedMessages
                                discardOptimisticTurn -> current.thread.messages.dropLast(1)
                                else -> current.thread.messages
                            },
                        reply = reply,
                    ),
            )
        }
        refreshList()
        if (started) onActed()
    }

    private fun updateThread(transform: (ChatThread) -> ChatThread) {
        mutable.update { it.copy(thread = transform(it.thread)) }
    }
}

private fun ChatState.canSend(thread: ChatThread): Boolean =
    modelReady && !answering && !deleting && !thread.loading && !thread.loadFailed

/** Whether [shown] is still the chat on the page, with nothing going on in it. */
private fun ChatState.canTakeSaved(shown: ChatThread): Boolean =
    thread == shown && !answering && !deleting && !shown.loading && !shown.loadFailed && shown.reply == null

private fun List<ChatMessage>.withDelta(delta: String): List<ChatMessage> {
    val last = lastOrNull()
    return if (last?.role == ChatRole.ASSISTANT) {
        dropLast(1) + last.copy(text = last.text + delta)
    } else {
        this + ChatMessage(ChatRole.ASSISTANT, delta)
    }
}
