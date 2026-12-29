package cf.construct.mobile.core.database

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.NO_SUCH_CONVERSATION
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
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.withContext
import kotlin.time.Clock

/**
 * A [Construct] that answers the reads and the deletes from the phone's copy. It starts no answer:
 * sending fails and stopping does nothing, and no event ever comes.
 *
 * @param dispatcher where the database is read and written.
 */
class DatabaseConstruct(
    private val store: CopyStore,
    private val dispatcher: CoroutineDispatcher = Dispatchers.Default,
) : Construct {
    override val chatEvents: Flow<ChatEvent> = emptyFlow()

    /** The list now, and again after each write to the conversations or their lines; a sync is one write. */
    override val conversationChanges: Flow<Unit> = store.conversationChanges().conflate()

    override val dashboardChanges: Flow<Unit> = store.dashboardChanges().conflate()

    /** The suggestions now, and again after each write that changes the list; a sync with nothing new is silent. */
    override val suggestions: Flow<Outcome<List<Suggestion>>> =
        store
            .suggestionChanges()
            .conflate()
            .map { onDisk { Outcome.Ok(store.suggestions()) } }
            .distinctUntilChanged()

    /** The presses that wait for the computer now, and again after each write to them. */
    override val waitingActs: Flow<Outcome<List<WaitingAct>>> =
        store
            .suggestionActChanges()
            .conflate()
            .map { onDisk { Outcome.Ok(store.suggestionActs()) } }
            .distinctUntilChanged()

    /** What the computer said at the last sync; a copy that cannot be read now says 0, and a sync asks again. */
    private val computerFormat: Flow<Int> =
        store
            .syncRecordChanges()
            .conflate()
            .map { (onDisk { Outcome.Ok(store.syncRecord().computerFormat) } as? Outcome.Ok)?.value ?: 0 }

    override val wordsTaken: Flow<Boolean> = computerFormat.map { it >= FORMAT_WORDS }.distinctUntilChanged()

    override val itemsTaken: Flow<Boolean> = computerFormat.map { it >= FORMAT_ITEMS }.distinctUntilChanged()

    override val stepsTold: Flow<Boolean> = computerFormat.map { it >= FORMAT_STEPS }.distinctUntilChanged()

    override suspend fun actOnSuggestion(
        id: String,
        act: SuggestionAct,
    ): Outcome<Unit> =
        onDisk {
            if (store.requestSuggestionAct(id, act, Clock.System.now().toString())) {
                Outcome.Ok(Unit)
            } else {
                Outcome.Failed(NO_SUCH_SUGGESTION)
            }
        }

    override suspend fun listConversations(): Outcome<List<ConversationSummary>> =
        onDisk { Outcome.Ok(store.conversations()) }

    override suspend fun getConversation(conversation: String): Outcome<List<ChatMessage>> =
        onDisk {
            store.messages(conversation)?.let { Outcome.Ok(it) } ?: Outcome.Failed(NO_SUCH_CONVERSATION)
        }

    override suspend fun deleteConversation(which: String): Outcome<Unit> =
        onDisk {
            store.deleteConversation(which)
            Outcome.Ok(Unit)
        }

    override suspend fun sendMessage(input: ChatInput): Outcome<Unit> = Outcome.Failed(NOT_AVAILABLE_YET)

    override suspend fun stopAnswer() = Unit

    /**
     * The facts now, and again after each write to the copy that changes them or the version. A write
     * that leaves what is read as it was gives nothing, so a sync that finds nothing new is silent.
     */
    override val memoryFacts: Flow<Outcome<MemoryFacts>> =
        store
            .factChanges()
            .conflate()
            .map { onDisk { Outcome.Ok(store.facts()) } }
            .distinctUntilChanged()

    override suspend fun getMemoryVersion(): Outcome<Long?> = onDisk { Outcome.Ok(store.memoryVersion()) }

    /** The facts belong to the computer: the copy refuses, and holds them as they were. */
    override suspend fun deleteMemoryFact(factId: String): Outcome<Unit> = Outcome.Failed(FACTS_READ_ONLY)

    /** Empties the copy; the copy cannot tell whether an erasure was already on, so it says it was not. */
    override suspend fun eraseEverything(): Outcome<EraseStarted> =
        onDisk {
            store.deleteEverything()
            Outcome.Ok(EraseStarted(running = false))
        }

    override suspend fun getErasing(): Outcome<Boolean> = Outcome.Ok(false)

    override suspend fun getDashboardNumbers(input: DashboardInput): Outcome<DashboardNumbers> =
        onDisk { store.numbers(input)?.let { Outcome.Ok(it) } ?: Outcome.Failed(NO_NUMBERS) }

    override suspend fun getTimeTracker(
        span: TrackerSpan,
        start: String,
    ): Outcome<TimeTrackerPeriod> =
        onDisk { store.timeTracker(span, start)?.let { Outcome.Ok(it) } ?: Outcome.Failed(NOT_SENT) }

    override suspend fun getDashboardDocument(): Outcome<DocumentState> = onDisk { Outcome.Ok(store.document()) }

    /** A copy that cannot be read or written (a damaged row, a full disk) is a failed call, not a crash. */
    @Suppress("TooGenericExceptionCaught")
    private suspend fun <T> onDisk(block: () -> Outcome<T>): Outcome<T> =
        withContext(dispatcher) {
            try {
                block()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                Outcome.Failed(UNREADABLE)
            }
        }

    companion object {
        const val UNREADABLE = "the copy could not be read"
        const val NOT_AVAILABLE_YET = "not available yet"
        const val FACTS_READ_ONLY = "the facts belong to the computer and cannot be deleted on the phone"
        const val NO_SUCH_SUGGESTION = "the copy holds no such suggestion"
        const val NOT_SENT = "the computer has not sent this period"
        const val NO_NUMBERS = "no numbers for these days"
    }
}
