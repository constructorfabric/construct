package cf.construct.mobile.core.construct

import cf.construct.mobile.core.model.ChatEvent
import cf.construct.mobile.core.model.ChatInput
import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ConversationSummary
import cf.construct.mobile.core.model.DashboardInput
import cf.construct.mobile.core.model.DashboardNumbers
import cf.construct.mobile.core.model.DocumentState
import cf.construct.mobile.core.model.EraseStarted
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionAct
import cf.construct.mobile.core.model.TimeTrackerPeriod
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.WaitingAct
import kotlinx.coroutines.flow.Flow

/** Why `getConversation` fails for an id the copy does not hold. */
const val NO_SUCH_CONVERSATION = "no such conversation"

/** Why a chat cannot start until a model is configured. */
const val NO_CHAT_MODEL = "no model is set"

interface ChatApi {
    /** The conversations, the newest first. */
    suspend fun listConversations(): Outcome<List<ConversationSummary>>

    suspend fun getConversation(conversation: String): Outcome<List<ChatMessage>>

    /** One conversation, or [cf.construct.mobile.core.model.DELETE_ALL_CONVERSATIONS]. */
    suspend fun deleteConversation(which: String): Outcome<Unit>

    /** An accepted send ends through [chatEvents], even if it fails before Start. A rejected send emits no events. */
    suspend fun sendMessage(input: ChatInput): Outcome<Unit>

    /** Asks for the running answer to end; the end comes as an event. */
    suspend fun stopAnswer()

    /** The events of the answers; collect it before sending to see every event. */
    val chatEvents: Flow<ChatEvent>

    /**
     * A signal, not the conversations: it comes when it is collected and after each change to the list or to
     * the lines of any conversation, whoever made it (a sync, an answer, a delete). A page that shows the list
     * reads it again on each signal. It never ends.
     */
    val conversationChanges: Flow<Unit>
}

interface MemoryApi {
    /**
     * Every fact of the person, with the profile's version: what the copy holds now, and again each
     * time it changes. It never ends and never throws. A read that fails is an [Outcome.Failed] item
     * and the stream goes on, so a collector gets the facts again once they can be read.
     */
    val memoryFacts: Flow<Outcome<MemoryFacts>>

    /** Only the profile's version. */
    suspend fun getMemoryVersion(): Outcome<Long?>

    /**
     * Deletes one fact by its id. Sending it again after a failure is safe. The phone's copy refuses it: a fact
     * belongs to the computer, and nothing the person does on the phone changes the computer.
     */
    suspend fun deleteMemoryFact(factId: String): Outcome<Unit>

    /** Asks for everything about the person to be erased; it does not wait for the end. */
    suspend fun eraseEverything(): Outcome<EraseStarted>

    /** Whether an erasure is still running. */
    suspend fun getErasing(): Outcome<Boolean>
}

interface DashboardApi {
    suspend fun getDashboardNumbers(input: DashboardInput): Outcome<DashboardNumbers>

    /**
     * The computer's Time tracker over the day that starts on [start] (`2026-12-01`), or over the week whose Monday
     * it is. A period the computer has not sent fails: that is "not sent", and not a period with no time.
     */
    suspend fun getTimeTracker(
        span: TrackerSpan,
        start: String,
    ): Outcome<TimeTrackerPeriod>

    /** The last good document, or none, and the problem of the file as it is now. */
    suspend fun getDashboardDocument(): Outcome<DocumentState>

    /**
     * A signal, not the dashboard: it comes when it is collected and after each change to the document or to
     * the numbers. A page that shows them reads them again on each signal. It never ends.
     */
    val dashboardChanges: Flow<Unit>
}

interface SuggestionApi {
    /**
     * The computer's suggestions as the copy holds them, the newest first: what the copy holds now, and again after
     * each change to it. A write that leaves the list as it was gives nothing. It never ends and never throws: a read
     * that fails is an [Outcome.Failed] item and the stream goes on.
     */
    val suggestions: Flow<Outcome<List<Suggestion>>>

    /**
     * What the person pressed on a suggestion that the computer has not taken yet, the oldest first: what the copy
     * holds now, and again after each change. It never ends and never throws, as [suggestions].
     */
    val waitingActs: Flow<Outcome<List<WaitingAct>>>

    /**
     * Whether the computer takes the person's words on a suggestion, as it said at the last sync: an older one does
     * not. It never ends and never throws, and gives a value only when it changes.
     */
    val wordsTaken: Flow<Boolean>

    /**
     * Whether the computer adds a suggestion as the person's item for the phone, as it said at the last sync: an older
     * one does not. It never ends and never throws, and gives a value only when it changes.
     */
    val itemsTaken: Flow<Boolean>

    /**
     * Whether the computer tells the steps of a run while it goes (see [StepsReader]), as it said at the last sync: an
     * older one does not. It never ends and never throws, and gives a value only when it changes.
     */
    val stepsTold: Flow<Boolean>

    /**
     * Writes down a press on a suggestion. It is a new object in the copy and goes to the computer at the next sync, at
     * once when the computer is connected, and waits there when it is not; nothing is sent twice. Failed when the copy
     * holds no such suggestion or cannot be written.
     */
    suspend fun actOnSuggestion(
        id: String,
        act: SuggestionAct,
    ): Outcome<Unit>
}

/** The one interface the screens use for chats, memory, the dashboard and the suggestions. */
interface Construct :
    ChatApi,
    MemoryApi,
    DashboardApi,
    SuggestionApi
