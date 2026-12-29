package cf.construct.mobile.core.database

import app.cash.sqldelight.coroutines.asFlow
import app.cash.sqldelight.db.SqlDriver
import cf.construct.mobile.core.database.sql.ConstructDatabase
import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.ConversationOrigin
import cf.construct.mobile.core.model.ConversationSummary
import cf.construct.mobile.core.model.DELETE_ALL_CONVERSATIONS
import cf.construct.mobile.core.model.DashboardDocument
import cf.construct.mobile.core.model.DashboardInput
import cf.construct.mobile.core.model.DashboardNumbers
import cf.construct.mobile.core.model.DocumentProblem
import cf.construct.mobile.core.model.DocumentState
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.MemoryLearned
import cf.construct.mobile.core.model.MemoryLink
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionAct
import cf.construct.mobile.core.model.TimeTrackerPeriod
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.WaitingAct
import cf.construct.mobile.core.model.takeCharacters
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlin.time.Clock
import kotlin.time.Instant
import kotlin.uuid.ExperimentalUuidApi
import kotlin.uuid.Uuid

/**
 * The phone's copy of the conversations, the linked profile and the dashboard, in SQLite. It has one method
 * per read, write and delete of the copy. A caller that must not block a thread runs these calls on
 * its own dispatcher.
 *
 * Structured values are kept as JSON text in the shape the types of `core/model` have today, and
 * enums by their names. A key that a type no longer has is ignored when a row is read, so removing a
 * field needs no migration. Adding a required field or renaming a field or a constant changes what
 * stored rows must look like, so it needs a migration that rewrites them, as a column change does.
 * A row that no longer reads fails the read, and the reads of [DatabaseConstruct] answer it as a
 * failure.
 */
@Suppress("TooManyFunctions", "LargeClass")
class CopyStore(
    driver: SqlDriver,
    /** The time of a delete the person makes on the phone (RFC 3339, UTC). */
    private val now: () -> String,
) {
    constructor(driver: SqlDriver) : this(driver, { Clock.System.now().toString() })

    private val queries = ConstructDatabase(driver).copyQueries

    fun conversations(): List<ConversationSummary> {
        val query =
            queries.listConversations { id, title, time, origin, preview ->
                val source =
                    when (origin) {
                        PHONE_ORIGIN -> ConversationOrigin.PHONE
                        CONTINUED_ORIGIN -> ConversationOrigin.CONTINUED
                        else -> ConversationOrigin.COMPUTER
                    }
                ConversationSummary(id, title, time, source, preview)
            }
        return query
            .executeAsList()
            .map { it to runCatching { Instant.parse(it.time) }.getOrNull() }
            .sortedWith(compareByDescending<Pair<ConversationSummary, Instant?>> { it.second }.thenBy { it.first.id })
            .map { it.first }
    }

    /** How the chat began, or null when the copy has no such chat (one the person deleted is none). */
    internal fun conversationOrigin(conversation: String): String? =
        queries.conversationOrigin(conversation).executeAsOneOrNull()

    internal fun chatRecords(conversation: String): List<String> = queries.recordsOf(conversation).executeAsList()

    private fun chatRow(conversation: String): ChatRow? =
        queries
            .conversationState(conversation) { origin, deletedAt, sent -> ChatRow(origin, deletedAt, sent.toInt()) }
            .executeAsOneOrNull()

    private fun storedLines(conversation: String): List<StoredLine> =
        queries
            .linesOf(conversation) { position, role, text, time ->
                StoredLine(position, ChatRole.valueOf(role), text, time)
            }.executeAsList()

    /**
     * The lines of the chat with the time each was said at. A line the phone wrote before the copy kept times has its
     * time in its record, which sits at the position of the line.
     */
    private fun timedLines(
        conversation: String,
        origin: String,
    ): List<StoredLine> =
        storedLines(conversation).map { line ->
            if (line.time != null || origin != PHONE_ORIGIN) {
                line
            } else {
                val time =
                    queries
                        .recordAt(conversation, line.position)
                        .executeAsOneOrNull()
                        ?.let { runCatching { PhoneRecord.read(it).time }.getOrNull() }
                StoredLine(line.position, line.role, line.text, time)
            }
        }

    /** Whether every line of the chat has its time, which the computer finds a line by. */
    internal fun hasTimes(conversation: String): Boolean = queries.untimedLines(conversation).executeAsOne() == 0L

    /**
     * What the chat core reads as the history of a chat: the records the core wrote for a chat of the phone, and for
     * a chat the computer holds the turns of its lines.
     */
    internal fun answerHistory(conversation: String): List<String> =
        queries.transactionWithResult {
            if (conversationOrigin(conversation) == PHONE_ORIGIN) {
                chatRecords(conversation)
            } else {
                turnRecords(conversation, storedLines(conversation))
            }
        }

    /**
     * A native record and its visible message, if any, are committed together. The chat takes the record at
     * [position] when it began on the phone; a chat the computer holds keeps only the line, which is then the next
     * one the computer has not taken.
     */
    internal fun appendPhoneRecord(
        record: PhoneRecord,
        position: Long,
        line: String,
    ) = queries.transaction {
        val row = chatRow(record.session)
        when {
            row == null -> {
                val message = checkNotNull(record.message)
                check(message.role == ChatRole.USER)
                val title = conversationTitle(message.text)
                queries.saveConversation(record.session, title, record.time)
                queries.setConversationOrigin(PHONE_ORIGIN, record.session)
            }

            row.deletedAt != null -> {
                error(DELETED)
            }

            else -> {
                queries.updateConversationTime(record.time, record.session)
            }
        }
        if (row == null || row.origin == PHONE_ORIGIN) queries.saveRecord(record.session, position, line)
        record.message?.let {
            val next = queries.nextPosition(record.session).executeAsOne()
            queries.saveMessage(record.session, next, it.role.name, it.text, record.time)
        }
    }

    /**
     * The person deletes a chat, or every chat they started on the phone ([DELETE_ALL_CONVERSATIONS]). The chat stays
     * as a row with no lines, to tell the computer at the next sync. A chat of the phone is told too when no answer of
     * the computer ever came for it: a push whose answer was lost may have made the chat there.
     */
    fun deletePhoneConversations(which: String): Outcome<Unit> =
        queries.transactionWithResult {
            if (which == DELETE_ALL_CONVERSATIONS) {
                queries.phoneConversations().executeAsList().forEach(::deleteChat)
            } else {
                deleteChat(which)
            }
            Outcome.Ok(Unit)
        }

    private fun deleteChat(id: String) {
        chatRow(id)?.takeIf { it.deletedAt == null } ?: return
        removeLinesOf(id)
        queries.markDeleted(now(), 1, id)
    }

    private fun removeLinesOf(id: String) {
        queries.deleteRecordsOf(id)
        queries.deleteMessagesOf(id)
    }

    private fun removeConversation(id: String) {
        removeLinesOf(id)
        queries.deleteConversation(id)
    }

    /** The messages of a conversation, or null when the copy has no such conversation. */
    fun messages(conversation: String): List<ChatMessage>? =
        queries.transactionWithResult {
            if (queries.conversationExists(conversation).executeAsOne() == 0L) {
                null
            } else {
                queries
                    .messagesOf(
                        conversation,
                    ) { role, text -> ChatMessage(ChatRole.valueOf(role), text) }
                    .executeAsList()
            }
        }

    /**
     * Stores a conversation with its messages; what the copy held for that id is replaced. A chat that is [timed] has
     * the time of the chat on each line, as a chat the computer sent has, so the phone can continue it; a chat that is
     * [continued] is one the computer forked.
     */
    internal fun saveConversation(
        conversation: ConversationSummary,
        messages: List<ChatMessage>,
        timed: Boolean = false,
        continued: Boolean = false,
    ) = queries.transaction {
        queries.deleteMessagesOf(conversation.id)
        queries.saveConversation(conversation.id, conversation.title, conversation.time)
        queries.updateConversation(conversation.title, conversation.time, conversation.id)
        if (continued) queries.setConversationOrigin(CONTINUED_ORIGIN, conversation.id)
        val time = conversation.time.takeIf { timed }
        messages.forEachIndexed { index, message ->
            queries.saveMessage(conversation.id, index.toLong(), message.role.name, message.text, time)
        }
        queries.setSent(messages.size.toLong(), conversation.id)
    }

    /** One conversation, or [cf.construct.mobile.core.model.DELETE_ALL_CONVERSATIONS]. */
    fun deleteConversation(which: String) =
        queries.transaction {
            if (which == DELETE_ALL_CONVERSATIONS) {
                queries.deleteAllRecords()
                queries.deleteAllMessages()
                queries.deleteAllConversations()
            } else {
                removeConversation(which)
            }
        }

    /** The linked profile the copy holds. */
    fun facts(): MemoryFacts =
        queries.transactionWithResult {
            val things =
                queries
                    .listThings { id, kind, property, value, storedAt, space, owner, cut ->
                        MemoryFact(
                            id,
                            kind,
                            property,
                            json.decodeFromString(JsonElement.serializer(), value),
                            storedAt,
                            space,
                            owner,
                            cut == 1L,
                        )
                    }.executeAsList()
            val links =
                queries
                    .listLinks { from, link, to, fields ->
                        MemoryLink(from, link, to, json.decodeFromString(JsonElement.serializer(), fields))
                    }.executeAsList()
            val learned = queries.listLearned(::MemoryLearned).executeAsList()
            MemoryFacts(things, memoryVersion(), links, learned)
        }

    /**
     * Signals when it is collected, and again after each write to the profile's tables. That covers the
     * profile's version too: it is written only in the transaction that rewrites the profile
     * ([saveFacts], [removeComputerData]), and `markSynced` leaves it alone. A write in a transaction
     * signals when the transaction ends, so a reader that answers the signal sees the whole write.
     */
    internal fun factChanges(): Flow<Unit> = queries.profileMarks().asFlow().map { }

    /**
     * Signals when it is collected, and again after each write to the conversations or the lines of any
     * of them: a sync, an answer of the phone's own, a delete. A reader answers the signal by reading the list
     * again, so it sees the whole write.
     */
    internal fun conversationChanges(): Flow<Unit> = queries.listConversations().asFlow().map { }

    /** Signals when collected, and after each write to the dashboard's document, numbers or Time tracker. */
    internal fun dashboardChanges(): Flow<Unit> = queries.dashboardMarks().asFlow().map { }

    fun memoryVersion(): Long? = queries.memoryVersion().executeAsOneOrNull()?.memory_version

    /**
     * Replaces the whole profile and its version. With [forgetToken], a profile the computer did not send also forgets
     * the token of the last one it did, so the next sync reads the computer's profile again.
     */
    internal fun saveFacts(
        facts: MemoryFacts,
        forgetToken: Boolean = false,
    ) = queries.transaction {
        writeProfile(facts)
        queries.startSync()
        queries.saveMemoryVersion(facts.version)
        if (forgetToken) queries.saveFactsToken(null)
    }

    private fun writeProfile(profile: MemoryFacts) {
        deleteProfile()
        profile.facts.forEach {
            queries.saveThing(
                it.factId,
                it.entityKind,
                it.property,
                json.encodeToString(JsonElement.serializer(), it.value),
                it.storedAt,
                it.space,
                it.owner,
                if (it.cut) 1L else 0L,
            )
        }
        profile.links.forEach {
            queries.saveLink(it.from, it.link, it.to, json.encodeToString(JsonElement.serializer(), it.fields))
        }
        profile.learned.forEach { queries.saveLearned(it.factId, it.tool, it.count) }
    }

    /** What the copy remembers about the computer it came from and how far it was brought up to date. */
    fun syncRecord(): SyncRecord =
        queries
            .readSync { computer, marker, facts, chats, dashboard, zone, done, at, suggestions, format ->
                val first = done == 1L
                SyncRecord(computer, marker, facts, chats, dashboard, suggestions, zone, first, at, format.toInt())
            }.executeAsOneOrNull() ?: SyncRecord()

    /** The chats the copy holds, as the sync reads the computer's list against them. */
    fun heldChats(): List<ChatOnCopy> =
        queries
            .heldChats { id, title, origin, sent, deleted, timed, unsent ->
                ChatOnCopy(
                    id = id,
                    title = title,
                    items = sent.toInt(),
                    timed = timed,
                    kept = deleted || unsent,
                    phone = origin == PHONE_ORIGIN,
                )
            }.executeAsList()

    /** The chats that have turns the computer does not hold yet, the oldest first. */
    fun chatsToSend(): List<String> = queries.chatsToSend().executeAsList()

    /** What the phone has to send into this chat, or null when there is nothing (or nothing that can be sent). */
    fun pendingChat(id: String): PendingChat? =
        queries.transactionWithResult {
            val row = chatRow(id)?.takeIf { it.deletedAt == null } ?: return@transactionWithResult null
            val lines = timedLines(id, row.origin)
            val turns = lines.drop(row.sent)
            if (turns.isEmpty() || turns.any { it.time == null }) return@transactionWithResult null
            val seen = if (row.sent == 0) null else lines[row.sent - 1].time ?: return@transactionWithResult null
            PendingChat(
                id = id,
                phone = row.origin == PHONE_ORIGIN,
                sent = row.sent,
                seen = seen,
                turns = turns.map { PendingTurn(it.role, checkNotNull(it.time), it.text) },
            )
        }

    /**
     * Puts [turns] in the place of the [count] turns that follow the first [sent] lines of the chat, which are too long
     * to send as they are. The lines the person adds meanwhile stay after them.
     */
    fun replacePending(
        id: String,
        sent: Int,
        count: Int,
        turns: List<PendingTurn>,
    ) = queries.transaction {
        chatRow(id)?.takeIf { it.deletedAt == null && it.sent == sent } ?: return@transaction
        val lines = storedLines(id)
        val first = lines.getOrNull(sent)?.position ?: return@transaction
        val later = lines.drop(sent + count)
        queries.deleteMessagesFrom(id, first)
        val written = turns.map { Triple(it.role, it.text, it.time) } + later.map { Triple(it.role, it.text, it.time) }
        written.forEachIndexed { index, (role, text, time) ->
            queries.saveMessage(id, first + index, role.name, text, time)
        }
    }

    /**
     * The computer took the first [through] lines of the chat. A chat the person deleted meanwhile has nothing to
     * move: its delete is still to be sent, as the person made it.
     */
    fun markSent(
        id: String,
        through: Int,
    ) = queries.transaction {
        val row = chatRow(id)?.takeIf { it.deletedAt == null } ?: return@transaction
        queries.setSent(maxOf(row.sent, through).toLong(), id)
    }

    /** The computer does not know the place the phone's chat is in: it is sent again from its first line. */
    fun resendFromStart(id: String) =
        queries.transaction {
            if (chatRow(id)?.origin == PHONE_ORIGIN) queries.setSent(0, id)
        }

    /**
     * Both sides wrote in the chat [id] after the line the phone sent from, so the computer put the phone's turns in a
     * new chat [fork] (none when the person deleted it). The lines after the first `sent` ones of [id] move to the
     * fork, behind the lines the computer holds of [id]; [pushed] of them are the computer's now. [id] stays as the
     * computer has it, and follows the computer from now on. A chat the person deleted meanwhile moves nothing: the
     * fork is deleted too, as the person meant the turns to go.
     */
    fun moveToFork(
        id: String,
        fork: String?,
        pushed: Int,
    ) = queries.transaction {
        val row = chatRow(id) ?: return@transaction
        val deletedAt = row.deletedAt
        if (deletedAt != null) {
            if (fork != null) deleteFork(fork, deletedAt)
            return@transaction
        }
        val lines = timedLines(id, row.origin)
        val kept = lines.take(row.sent)
        val moved = lines.drop(row.sent)
        if (fork != null && moved.isNotEmpty()) writeFork(id, fork, kept + moved, row.sent + pushed)
        moved.firstOrNull()?.let { queries.deleteMessagesFrom(id, it.position) }
        if (row.origin == PHONE_ORIGIN) {
            queries.deleteRecordsOf(id)
            queries.setConversationOrigin(COMPUTER_ORIGIN, id)
        }
        kept.lastOrNull()?.time?.let { queries.updateConversationTime(it, id) }
        if (kept.isEmpty()) removeConversation(id)
    }

    /** The fork the computer made of a chat the person had deleted already is a delete still to be sent. */
    private fun deleteFork(
        fork: String,
        deletedAt: String,
    ) {
        removeConversation(fork)
        queries.saveConversation(fork, "", deletedAt)
        queries.markDeleted(deletedAt, 1, fork)
    }

    private fun writeFork(
        id: String,
        fork: String,
        lines: List<StoredLine>,
        sent: Int,
    ) {
        val title = queries.conversationTitle(id).executeAsOne()
        removeConversation(fork)
        queries.saveConversation(fork, title, lines.last().time.orEmpty())
        queries.setConversationOrigin(CONTINUED_ORIGIN, fork)
        queries.setSent(sent.toLong(), fork)
        lines.forEachIndexed { index, line ->
            queries.saveMessage(fork, index.toLong(), line.role.name, line.text, line.time)
        }
    }

    /** The computer says it deleted this chat: it goes from the phone, with the lines the phone had not sent. */
    fun markDeletedByComputer(
        id: String,
        time: String,
    ) = queries.transaction {
        if (chatRow(id) == null) return@transaction
        removeLinesOf(id)
        queries.markDeleted(time, 0, id)
    }

    /** The deletes the person made on the phone that the computer has not taken, the oldest first. */
    fun pendingDeletes(): List<PendingDelete> =
        queries.pendingDeletes { id, deletedAt -> PendingDelete(id, deletedAt.orEmpty()) }.executeAsList()

    /** The computer took the delete of this chat. */
    fun deleteTaken(id: String) = queries.clearDeletePending(id)

    /**
     * The copy now belongs to the computer with this identity, because the phone has just paired with it.
     * - The same computer again keeps the copy and its tokens. It forgets the reset marker: a computer drops its
     *   marker when it unpairs its last phone and makes a new one for the next pairing, so a different marker
     *   after a pairing is not an erase. The next check takes the computer's marker as the first it has seen, and
     *   the sync that is applied saves it. An erase that happened while the phone was not paired, or before that
     *   first sync is applied, is not seen as one; the sync still removes what the computer no longer has, and the
     *   chats started on the phone stay.
     * - A copy that has no computer takes it and keeps what it holds.
     * - Another computer empties the copy of what came from the old one (the facts, the chats of the computer, the
     *   dashboard and the record of the sync) in one transaction, so no page reads it half emptied, and the copy then
     *   waits for its first copy from the new one.
     *
     * What the phone started and its model setup stay in every case.
     */
    fun adoptComputer(identity: String) =
        queries.transaction {
            val kept = syncRecord().computer
            if (kept == identity) {
                queries.forgetResetMarker()
            } else {
                if (kept != null) removeCopyOfComputer()
                queries.startSync()
                queries.saveComputer(identity)
            }
        }

    /**
     * The computer erased everything about the person since the copy last saw it: the copy is emptied, the
     * chats started on the phone too, and keeps [marker] as the marker it has seen. The computer it came from
     * and the fact that it was completely copied stay, so the page shows an empty copy and not a loading screen.
     * It is a transaction of its own that commits before the refill, so a refill that is cut leaves the copy empty,
     * as the computer is. An answer that is being written into a chat of the phone at that moment ends as an error,
     * because the chat it continues is gone.
     */
    fun reset(marker: String) =
        queries.transaction {
            val record = syncRecord()
            emptyCopy()
            queries.startSync()
            record.computer?.let(queries::saveComputer)
            if (record.firstCopyDone) queries.saveFirstCopyDone()
            queries.saveResetMarker(marker)
        }

    /**
     * Applies one whole sync in one transaction, so a reader sees the copy as it was or as it is after the sync,
     * never between. A change that the copy already holds is not written again.
     *
     * @throws CopyChanged when the copy belongs to another computer than the update, or when a chat that continues
     * what the copy holds finds another number of lines there.
     */
    fun applySync(update: CopyUpdate) =
        queries.transaction {
            if (syncRecord().computer != update.computer) throw CopyChanged()
            queries.startSync()
            update.suggestions?.let(::applySuggestions)
            // An older computer changes what a type holds by the older commands: its token says nothing of it any more.
            if (update.format < FORMAT_TYPES) queries.deleteTypeTokens()
            update.types.forEach(::applyType)
            update.resetMarker?.let(queries::saveResetMarker)
            queries.saveSyncedAt(update.syncedAt)
            queries.saveComputerFormat(update.format.toLong())
            queries.saveFirstCopyDone()
        }

    /** The linked profile of the computer is now this. */
    fun replaceFacts(update: FactsUpdate) =
        queries.transaction {
            val held = facts()
            val profile = update.profile
            if (held.facts != profile.facts || held.links != profile.links || held.learned != profile.learned) {
                writeProfile(profile)
                // The computer gives no version that fits the stream of the profile, so the copy counts its own: each
                // change is the next version, and that is what makes the stream give the page the new profile.
                // Nothing on the profile, no version.
                queries.saveMemoryVersion(if (profile.facts.isEmpty()) null else (held.version ?: 0L) + 1L)
            }
            queries.saveFactsToken(update.token)
        }

    /** The dashboard of the computer and its Time tracker are now these. */
    fun replaceDashboard(update: DashboardUpdate) =
        queries.transaction {
            update.document?.let { saveDocument(DocumentState(it, null)) } ?: queries.deleteDocument()
            queries.deleteAllNumbers()
            update.numbers.forEach { (input, numbers) -> saveNumbers(input, numbers) }
            queries.deleteAllTracker()
            update.tracker.forEach(::saveTracker)
            queries.saveDashboardToken(update.token, update.zone)
        }

    /** The chats of the computer are now these. What the phone has of its own in them stays, see [ChatsUpdate]. */
    fun replaceChats(update: ChatsUpdate) =
        queries.transaction {
            val listed = update.chats.map { it.id }.toSet()
            queries
                .listedConversations()
                .executeAsList()
                .filter { it !in listed }
                .forEach(::removeConversation)
            update.chats.forEach(::applyChat)
            queries.saveChatsToken(update.token)
        }

    private fun applyChat(chat: ChatUpdate) {
        val row = chatRow(chat.id)
        val deletedAt = chat.deletedAt
        if (deletedAt != null) {
            removeLinesOf(chat.id)
            if (row == null) queries.saveConversation(chat.id, "", deletedAt)
            queries.markDeleted(deletedAt, 0, chat.id)
        } else if (row != null && row.origin == PHONE_ORIGIN) {
            if (continuesPhoneChat(chat, row)) continuePhoneChat(chat)
        } else if (!writtenByThePhone(chat.id, row)) {
            writeChat(chat)
        }
    }

    /**
     * Whether the lines of the update are the computer's lines of a chat of the phone, after exactly the lines the
     * phone sent. Any other update does not touch the chat: what the phone wrote meanwhile is sent at the next sync,
     * and the computer's lines are read after it.
     */
    private fun continuesPhoneChat(
        chat: ChatUpdate,
        row: ChatRow,
    ): Boolean =
        chat.lines.isNotEmpty() &&
            row.deletedAt == null &&
            chat.from == row.sent &&
            queries.messageCount(chat.id).executeAsOne() == row.sent.toLong()

    /**
     * The person went on in a chat of the phone on the computer: its lines follow the phone's, and each turn is a
     * record too, which is what the phone's answer is given as the history of the chat. The chat stays the phone's own.
     */
    private fun continuePhoneChat(chat: ChatUpdate) {
        val held = chat.from.toLong()
        val lines =
            chat.lines.mapIndexed { index, line ->
                StoredLine(held + index, line.message.role, line.message.text, line.time.ifEmpty { null })
            }
        lines.forEach { queries.saveMessage(chat.id, it.position, it.role.name, it.text, it.time) }
        val records = chatRecords(chat.id).size
        turnRecords(chat.id, lines).forEachIndexed { index, record ->
            queries.saveRecord(chat.id, (records + index).toLong(), record)
        }
        queries.setSent(held + lines.size, chat.id)
        chat.time?.let { queries.updateConversationTime(it, chat.id) }
    }

    /**
     * A chat the person deleted on the phone stays so until the computer takes the delete, and a chat of the phone or
     * with lines the computer has not taken is written by the phone, not by the list.
     */
    private fun writtenByThePhone(
        id: String,
        row: ChatRow?,
    ): Boolean =
        row != null &&
            (row.deletedAt != null || row.origin == PHONE_ORIGIN || queries.messageCount(id).executeAsOne() > row.sent)

    private fun writeChat(chat: ChatUpdate) {
        val held = queries.messageCount(chat.id).executeAsOne()
        if (chat.from == 0) {
            queries.deleteMessagesOf(chat.id)
        } else if (held != chat.from.toLong()) {
            throw CopyChanged()
        }
        // The first write makes the chat; a title the computer changed is written on every sync, and the time moves
        // only when the chat has a new line (a chat that has none keeps the time it had).
        queries.saveConversation(chat.id, chat.title, chat.time.orEmpty())
        queries.updateConversationTitle(chat.title, chat.id)
        val origin = if (chat.origin == CONTINUED_ORIGIN) CONTINUED_ORIGIN else COMPUTER_ORIGIN
        queries.setConversationOrigin(origin, chat.id)
        chat.time?.let { queries.updateConversationTime(it, chat.id) }
        chat.lines.forEachIndexed { index, line ->
            queries.saveMessage(
                chat.id,
                (chat.from + index).toLong(),
                line.message.role.name,
                line.message.text,
                line.time.ifEmpty { null },
            )
        }
        queries.setSent((chat.from + chat.lines.size).toLong(), chat.id)
    }

    private fun applyType(update: TypeUpdate) {
        update.write()
        queries.saveTypeToken(update.type, update.token)
    }

    /** The token of the objects of this type that the copy holds; null when it has none of them from this computer. */
    fun typeToken(type: String): String? = queries.typeToken(type).executeAsOneOrNull()

    /**
     * What the copy holds of the suggestions, the objects of [type], is not what it was when their token came: the
     * list is read at the next chance, also when the computer has the same token for it again (a run that ended as the
     * one before it).
     */
    fun readSuggestionsAgain(type: String) =
        queries.transaction {
            queries.deleteTypeToken(type)
            queries.saveSuggestionsToken(null)
        }

    private fun applySuggestions(update: SuggestionsUpdate) {
        replaceSuggestions(update.suggestions)
        queries.saveSuggestionsToken(update.token)
    }

    /**
     * The suggestions are now these, whichever way they came. A press on one the computer no longer lists has nothing
     * to act on, and the token of the older command no longer stands for what the copy holds.
     */
    fun replaceSuggestions(suggestions: List<Suggestion>) =
        queries.transaction {
            saveSuggestions(suggestions)
            val listed = suggestions.map { it.id }.toSet()
            for (act in suggestionActs()) if (act.suggestionId !in listed) queries.deleteSuggestionAct(act.suggestionId)
            queries.saveSuggestionsToken(null)
        }

    /** Replaces the suggestions when they differ from the ones held; the same list is not written again. */
    internal fun saveSuggestions(suggestions: List<Suggestion>) {
        if (suggestions() == suggestions) return
        queries.transaction {
            queries.deleteAllSuggestions()
            suggestions.forEachIndexed { position, suggestion ->
                queries.saveSuggestion(
                    position.toLong(),
                    suggestion.id,
                    json.encodeToString(Suggestion.serializer(), suggestion),
                )
            }
        }
    }

    /** The suggestions of the computer as the copy holds them, the newest first. */
    fun suggestions(): List<Suggestion> =
        queries.listSuggestions().executeAsList().map { json.decodeFromString(Suggestion.serializer(), it) }

    /**
     * The person pressed [act] on the suggestion [id]: it waits in the copy until the computer takes it. A press on a
     * suggestion that already has one waiting replaces it, and so does a new press after a refusal. False when the copy
     * holds no such suggestion. [press] is the id of the press, another one each time.
     */
    fun requestSuggestionAct(
        id: String,
        act: SuggestionAct,
        at: String,
        press: String = newPressId(),
    ): Boolean =
        queries.transactionWithResult {
            val known = suggestions().any { it.id == id }
            if (known) queries.saveSuggestionAct(id, act.kind.name, act.option, at, act.words, press)
            known
        }

    /** What waits for the computer, the oldest first. */
    fun suggestionActs(): List<WaitingAct> =
        queries
            .listSuggestionActs { id, kind, option, refused, words, press ->
                WaitingAct(id, SuggestionAct(ActKind.valueOf(kind), option, words), refused, press)
            }.executeAsList()

    /** The computer took the press on this suggestion (or it is done there already): it does not wait any more. */
    fun suggestionActTaken(id: String) = queries.deleteSuggestionAct(id)

    /**
     * The computer did the press on this suggestion, and keeps it as [now] (null: in no list any more). Both are
     * written at once, so the card is never as if nothing had been pressed until the sync ends.
     */
    fun suggestionActDone(
        id: String,
        now: Suggestion?,
    ) = queries.transaction {
        queries.deleteSuggestionAct(id)
        saveSuggestions(suggestions().mapNotNull { if (it.id == id) now else it })
    }

    /** The computer will not do the press on this suggestion, for [reason]: it stays, shown as refused. */
    fun suggestionActRefused(
        id: String,
        reason: String,
    ) = queries.refuseSuggestionAct(reason, id)

    /** The waiting presses as a change signal, see [dashboardChanges]. */
    internal fun suggestionActChanges(): Flow<Unit> =
        queries
            .listSuggestionActs {
                _,
                _,
                _,
                _,
                _,
                _,
                ->
            }.asFlow()
            .map { }

    /** The record of the sync as a change signal, see [dashboardChanges]. */
    internal fun syncRecordChanges(): Flow<Unit> = queries.lastSync().asFlow().map { }

    /** A signal, not the suggestions: a change signal for the list, see [dashboardChanges]. */
    internal fun suggestionChanges(): Flow<Unit> = queries.listSuggestions().asFlow().map { }

    /** Removes the computer's copy while preserving phone chats and their native records. */
    fun removeComputerCopy() = queries.transaction { removeCopyOfComputer() }

    private fun removeCopyOfComputer() {
        queries.chatsOfComputer().executeAsList().forEach(::removeConversation)
        // The chats of the phone were sent to that computer, and the next one has none of them.
        queries.forgetSent()
        removeComputerData()
    }

    /**
     * Empties the conversations, the facts, the dashboard and the record of the sync. A chat of the phone that the
     * computer holds, or a delete it has not taken, is kept as a delete still to be sent: the chat does not come back
     * with the next sync.
     */
    fun deleteEverything() =
        queries.transaction {
            val toForget = queries.chatsToForget().executeAsList()
            emptyCopy()
            toForget.forEach {
                val time = now()
                queries.saveConversation(it, "", time)
                queries.markDeleted(time, 1, it)
            }
        }

    private fun emptyCopy() {
        queries.deleteAllRecords()
        queries.deleteAllMessages()
        queries.deleteAllConversations()
        removeComputerData()
    }

    private fun deleteProfile() {
        queries.deleteAllThings()
        queries.deleteAllLinks()
        queries.deleteAllLearned()
    }

    private fun removeComputerData() {
        deleteProfile()
        queries.deleteDocument()
        queries.deleteAllNumbers()
        queries.deleteAllTracker()
        queries.deleteAllSuggestions()
        queries.deleteAllSuggestionActs()
        queries.deleteTypeTokens()
        queries.deleteSync()
    }

    fun document(): DocumentState =
        queries
            .documentRow { document, problem ->
                DocumentState(
                    document?.let { json.decodeFromString(DashboardDocument.serializer(), it) },
                    problem?.let { json.decodeFromString(DocumentProblem.serializer(), it) },
                )
            }.executeAsOneOrNull() ?: DocumentState(null, null)

    internal fun saveDocument(state: DocumentState) =
        queries.saveDocument(
            state.document?.let { json.encodeToString(DashboardDocument.serializer(), it) },
            state.problem?.let { json.encodeToString(DocumentProblem.serializer(), it) },
        )

    /** The numbers stored for exactly this input, or null. */
    fun numbers(input: DashboardInput): DashboardNumbers? =
        queries
            .numbersFor(inputKey(input))
            .executeAsOneOrNull()
            ?.let { json.decodeFromString(DashboardNumbers.serializer(), it) }

    internal fun saveNumbers(
        input: DashboardInput,
        numbers: DashboardNumbers,
    ) = queries.saveNumbers(inputKey(input), json.encodeToString(DashboardNumbers.serializer(), numbers))

    /** The Time tracker the computer sent for this day, or for the week of this Monday; null if it sent none. */
    fun timeTracker(
        span: TrackerSpan,
        start: String,
    ): TimeTrackerPeriod? =
        queries
            .trackerFor(span.name, start)
            .executeAsOneOrNull()
            ?.let { json.decodeFromString(TimeTrackerPeriod.serializer(), it) }

    internal fun saveTracker(period: TimeTrackerPeriod) =
        queries.saveTracker(
            period.span.name,
            period.start,
            json.encodeToString(TimeTrackerPeriod.serializer(), period),
        )

    /** When the copy was last brought up to date (RFC 3339), or null if it never was. */
    internal fun lastSync(): String? = queries.lastSync().executeAsOneOrNull()?.synced_at

    internal fun markSynced(at: String) =
        queries.transaction {
            queries.startSync()
            queries.saveSyncedAt(at)
        }

    private fun inputKey(input: DashboardInput) = json.encodeToString(DashboardInput.serializer(), input)

    private companion object {
        const val TITLE_LENGTH = 60
        const val DELETED = "the conversation was deleted"

        fun conversationTitle(text: String): String = text.takeCharacters(TITLE_LENGTH)

        val json = Json { ignoreUnknownKeys = true }
    }
}

@OptIn(ExperimentalUuidApi::class)
private fun newPressId(): String = Uuid.random().toString()
