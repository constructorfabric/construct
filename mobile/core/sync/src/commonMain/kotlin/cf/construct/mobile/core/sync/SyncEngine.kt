package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerAccess
import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.connection.ComputerLink
import cf.construct.mobile.core.connection.ComputerReach
import cf.construct.mobile.core.construct.SuggestionActs
import cf.construct.mobile.core.database.COMPUTER_ORIGIN
import cf.construct.mobile.core.database.ChatOnCopy
import cf.construct.mobile.core.database.ChatUpdate
import cf.construct.mobile.core.database.ChatsUpdate
import cf.construct.mobile.core.database.CopiedLine
import cf.construct.mobile.core.database.CopyChanged
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.CopyUpdate
import cf.construct.mobile.core.database.DashboardUpdate
import cf.construct.mobile.core.database.FactsUpdate
import cf.construct.mobile.core.database.SyncRecord
import cf.construct.mobile.core.model.MemoryFacts
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlin.time.Clock

/** The three steps of a copy, in the order they are made. */
enum class SyncStep { MEMORY, CHATS, DASHBOARD }

/**
 * How far one step has come: how many items it has copied, and how many there are once the step knows (the
 * facts and the numbers are counted as their pages come, so their total is known only when they end).
 */
data class StepProgress(
    val step: SyncStep,
    val copied: Int = 0,
    val total: Int? = null,
    val done: Boolean = false,
)

/** How one run of a sync ended. */
sealed interface SyncResult {
    /** The copy is as the computer is now. Nothing was written to it when nothing had changed. */
    data object Done : SyncResult

    /** The computer was not reached, for the reason of [link]. The copy is as it was. */
    data class Missed(
        val link: ComputerLink,
    ) : SyncResult

    /** The computer answered but not what a sync needs (it is erasing), or the copy moved on. The copy is as it was. */
    data object Cut : SyncResult
}

/** What the sync holder asks of a sync: to run one, and to say how the copy stands. */
interface Syncer {
    /**
     * Brings the copy up to date with the computer, whole or not at all. [progress] says how far each step has
     * come while the first copy is made, and is called from another thread than the caller's.
     */
    suspend fun sync(progress: (StepProgress) -> Unit = {}): SyncResult

    /** What the copy remembers: the computer, the time of the last sync, and whether a first copy is whole. */
    fun record(): SyncRecord
}

/** The most times a part is read again when it keeps changing under the reader. */
private const val MAX_READS = 3

/**
 * Copies what the paired computer keeps into the copy on the phone: its facts, its chats and its dashboard.
 *
 * One run asks the computer which parts changed (a token for each, kept from the last copy), reads whole the
 * parts that did, and then applies everything in one transaction of the copy ([CopyStore.applySync]), so a reader
 * of the copy sees it as it was or as it is, and a sync that is cut (the computer stops, the network is lost, the
 * caller is cancelled) leaves it as it was. No text of a fact or a chat and no number is put into a log or an error.
 *
 * Before it reads, it sends what the person did on the phone since the last sync: the turns of the chats and the
 * deletes of chats (see [SyncPush]). That is all it writes to the computer, and a sync that is cut sends nothing
 * twice and loses nothing.
 *
 * It also holds the rules of the two things that empty a copy: a computer that erased everything about the person
 * (its reset marker differs from the one the copy kept: the copy is emptied, the chats started on the phone too,
 * and refilled), and another computer than the one the copy came from (the copy of the old computer's data goes).
 */
class SyncEngine(
    private val computer: ComputerAccess,
    private val copy: CopyStore,
    private val dispatcher: CoroutineDispatcher = Dispatchers.Default,
    private val now: () -> String = { Clock.System.now().toString() },
) : Syncer {
    private val running = Mutex()

    /**
     * What the person does to a suggestion on the phone. A call takes its turn with the syncs, so a sync never writes
     * the list it read before the call over what the call answered.
     */
    val suggestionActs: SuggestionActs = PhoneSuggestionActs(computer, copy, running, dispatcher)

    override fun record(): SyncRecord = copy.syncRecord()

    override suspend fun sync(progress: (StepProgress) -> Unit): SyncResult =
        running.withLock {
            when (val reached = computer.reach { fetch(it, progress) }) {
                is ComputerReach.Missed -> SyncResult.Missed(reached.link)
                is ComputerReach.Reached -> reached.value?.let { apply(it) } ?: SyncResult.Cut
            }
        }

    /** What one run read from the computer, ready to be applied to the copy in one transaction. */
    private class Fetched(
        val update: CopyUpdate,
    )

    private fun fetch(
        channel: ComputerChannel,
        progress: (StepProgress) -> Unit,
    ): Fetched? =
        try {
            val identity = channel.identity
            var record = stored { copy.syncRecord() }
            // The pairing already did this. A copy that still belongs to another computer (a pairing that was cut
            // between the two stores) is emptied here, before anything of this computer is read into it.
            if (record.computer != identity) {
                stored { copy.adoptComputer(identity) }
                record = stored { copy.syncRecord() }
            }
            var check = channel.check()
            val marker = check.reset
            // A copy that has not seen a marker takes the computer's current one and empties nothing: only a marker
            // that differs from one the copy saw means that the computer erased everything.
            if (marker != null && record.resetMarker != null && record.resetMarker != marker) {
                stored { copy.reset(marker) }
                record = stored { copy.syncRecord() }
            }
            // What the computer holds of the chats changes by what it takes, so the tokens are asked again.
            if (SyncPush(channel, copy, now).run(check.format)) check = channel.check()
            Fetched(
                CopyUpdate(
                    computer = identity,
                    syncedAt = now(),
                    resetMarker = marker,
                    facts = changed(check.facts, record.factsToken) { facts(channel, progress) },
                    chats = changed(check.chats, record.chatsToken) { chats(channel, progress) },
                    dashboard = changed(check.dashboard, record.dashboardToken) { dashboard(channel, progress) },
                    suggestions = changed(check.suggestions, record.suggestionsToken) { channel.suggestions() },
                    computerFormat = check.format,
                ),
            )
        } catch (_: Cut) {
            null
        }

    /**
     * Reads a part when the computer can give it (it has a token) and the copy does not hold that token. A part the
     * computer cannot give now is left as it is, and read at a later sync: the others are not held back by it.
     */
    private fun <T> changed(
        now: String?,
        kept: String?,
        read: () -> T,
    ): T? = if (now == null || now == kept) null else readAgainWhenPartsMoved(read)

    private fun <T> readAgainWhenPartsMoved(read: () -> T): T? {
        repeat(MAX_READS) {
            try {
                return read()
            } catch (_: PartChanged) {
                // The pages did not fit together: read it again.
            } catch (_: PartUnavailable) {
                return null
            }
        }
        throw Cut()
    }

    private fun facts(
        channel: ComputerChannel,
        progress: (StepProgress) -> Unit,
    ): FactsUpdate {
        progress(StepProgress(SyncStep.MEMORY))
        // The step counts the facts the person has, the things of the profile, and not the old facts that come
        // first on the page or the links and sources that come after the things.
        val read =
            channel.pages("sync-facts", counted = { thing(it) != null }) {
                progress(StepProgress(SyncStep.MEMORY, copied = it))
            }
        // A page with no thing at all comes from a computer that cannot serve the linked profile: its facts are kept
        // as things, so the copy is not left empty (and not stuck empty under the token of that page).
        val things = read.items.mapNotNull(::thing).ifEmpty { read.items.mapNotNull(::legacyFact) }
        val ids = things.mapTo(HashSet()) { it.factId }
        // A link or a source of a thing that is not in the copy would point at nothing.
        val links = read.items.mapNotNull(::link).filter { it.from in ids && it.to in ids }
        val learned = read.items.mapNotNull(::learned).filter { it.factId in ids }
        // The last count is of the things the copy keeps. With things on the page it is the count the pages came
        // with, so the two agree; a computer that sends only old facts has them counted once they are all here.
        progress(StepProgress(SyncStep.MEMORY, things.size, things.size, done = true))
        return FactsUpdate(read.token, MemoryFacts(things, null, links, learned))
    }

    private fun chats(
        channel: ComputerChannel,
        progress: (StepProgress) -> Unit,
    ): ChatsUpdate {
        progress(StepProgress(SyncStep.CHATS))
        val held = stored { copy.heldChats() }.associateBy(ChatOnCopy::id)
        val list = channel.pages("sync-chats") { progress(StepProgress(SyncStep.CHATS, copied = it)) }
        val headers = list.items.mapNotNull(::chatHeader)
        val chats =
            headers.mapIndexed { index, header ->
                progress(StepProgress(SyncStep.CHATS, copied = index, total = headers.size))
                chat(channel, header, held[header.id], list.token)
            }
        progress(StepProgress(SyncStep.CHATS, headers.size, headers.size, done = true))
        return ChatsUpdate(list.token, chats)
    }

    /**
     * A chat that grew is read from the line the copy stops at. A chat the copy holds more lines of than the
     * computer counts is read whole and replaces it, and a chat that has the lines it should is not read at all.
     * A chat the computer deleted has no lines to read, and a chat the copy keeps for itself (the person deleted it, or
     * it has turns the computer does not hold yet) is not read either: what the phone has is not replaced by what the
     * computer has. A chat that began on the phone is never replaced either, but when the computer holds more lines of
     * it than the phone sent (the person went on in it there), those lines are read and follow the phone's.
     */
    private fun chat(
        channel: ComputerChannel,
        header: ChatHeader,
        held: ChatOnCopy?,
        token: String,
    ): ChatUpdate {
        val origin = header.origin ?: COMPUTER_ORIGIN
        val deletedAt = header.deletedAt?.ifEmpty { now() }
        return when {
            deletedAt != null -> ChatUpdate(header.id, "", null, 0, emptyList(), origin, deletedAt)
            held?.kept == true -> ChatUpdate(header.id, header.title, null, held.items, emptyList(), origin)
            held?.phone == true -> continuePhoneChat(channel, header, held, token)
            else -> readChat(channel, header, held, token)
        }
    }

    /** The lines the computer added to a chat of the phone, from the line the copy stops at; none if it added none. */
    private fun continuePhoneChat(
        channel: ComputerChannel,
        header: ChatHeader,
        held: ChatOnCopy,
        token: String,
    ): ChatUpdate {
        val lines =
            if (header.count > held.items) {
                channel.pages("sync-chat", id = header.id, from = held.items, token = token).items.map(::chatLine)
            } else {
                emptyList()
            }
        return ChatUpdate(
            header.id,
            header.title,
            lines.lastOrNull()?.time,
            held.items,
            lines.map { CopiedLine(it.message, it.time.orEmpty()) },
            header.origin ?: COMPUTER_ORIGIN,
        )
    }

    /** The lines of a chat the copy does not hold yet, read from where the copy stops. */
    private fun readChat(
        channel: ComputerChannel,
        header: ChatHeader,
        held: ChatOnCopy?,
        token: String,
    ): ChatUpdate {
        val from = held?.takeIf { it.items <= header.count && it.timed }?.items ?: 0
        val lines =
            if (from < header.count) {
                channel.pages("sync-chat", id = header.id, from = from, token = token).items.map(::chatLine)
            } else {
                emptyList()
            }
        val time = lines.lastOrNull()?.time ?: header.started.takeIf { from == 0 }
        return ChatUpdate(
            header.id,
            header.title,
            time,
            from,
            lines.map { CopiedLine(it.message, it.time.orEmpty()) },
            header.origin ?: COMPUTER_ORIGIN,
        )
    }

    private fun dashboard(
        channel: ComputerChannel,
        progress: (StepProgress) -> Unit,
    ): DashboardUpdate {
        progress(StepProgress(SyncStep.DASHBOARD))
        val document = channel.document()
        // The step counts the numbers, as it does at the end, and not the Time tracker items beside them.
        val read =
            channel.pages("sync-dashboard", token = document.token, counted = { dashboardNumbers(it) != null }) {
                progress(StepProgress(SyncStep.DASHBOARD, copied = it))
            }
        val numbers = read.items.mapNotNull(::dashboardNumbers)
        val behind = read.items.mapNotNull(::trackerSessions).toMap()
        val parts = read.items.mapNotNull(::trackerTaskPart)
        val tracker =
            read.items.mapNotNull(::timeTrackerPeriod).map { period ->
                val withSessions = behind[period.span to period.start]?.let { period.copy(sessions = it) } ?: period
                withSessions.withWholeTasks(parts)
            }
        progress(StepProgress(SyncStep.DASHBOARD, numbers.size, numbers.size, done = true))
        return DashboardUpdate(
            read.token,
            document.zone,
            document.document?.let(::dashboardDocument),
            numbers,
            tracker,
        )
    }

    /** One transaction of the copy. A copy that moved on, or cannot be written, is a sync that is cut. */
    @Suppress("TooGenericExceptionCaught")
    private suspend fun apply(fetched: Fetched): SyncResult =
        withContext(dispatcher) {
            try {
                copy.applySync(fetched.update)
                SyncResult.Done
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: CopyChanged) {
                SyncResult.Cut
            } catch (_: Exception) {
                SyncResult.Cut
            }
        }
}
