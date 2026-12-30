package cf.construct.mobile.core.database

import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.DashboardDocument
import cf.construct.mobile.core.model.DashboardInput
import cf.construct.mobile.core.model.DashboardNumbers
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.TimeTrackerPeriod

/**
 * What the copy remembers about where it came from and how far it has been brought up to date. A copy that
 * never synced has no computer, no marker and no tokens.
 */
data class SyncRecord(
    /** The fingerprint of the certificate of the computer the copy came from. */
    val computer: String? = null,
    /** The marker of the computer's last erasure that the copy has seen. */
    val resetMarker: String? = null,
    /** The token of each part as the computer gave it when that part was last copied. */
    val factsToken: String? = null,
    val chatsToken: String? = null,
    val dashboardToken: String? = null,
    val suggestionsToken: String? = null,
    /** The time zone of the computer's days. */
    val zone: String? = null,
    /** Whether one whole sync from [computer] has been applied. */
    val firstCopyDone: Boolean = false,
    /** When the copy was last brought up to date (RFC 3339). */
    val syncedAt: String? = null,
    /** The version of the sync format the computer said it has at the last sync. */
    val computerFormat: Int = 0,
)

/** The first format of the computer that takes the person's words on a suggestion with the id of the press. */
const val FORMAT_WORDS = 6

/** The first format of the computer that tells the steps of a run while it goes. */
const val FORMAT_STEPS = 7

/** The first format of the computer that gives and takes objects of any type. */
const val FORMAT_TYPES = 8

/** The first format of the computer that adds a suggestion as the person's item for the phone. */
const val FORMAT_ITEMS = 9

/**
 * A chat as the copy holds it, for reading the computer's list against it. [items] is how many lines of it the
 * computer holds, which decides what is still to be fetched. [timed] is false for a chat copied before the lines had
 * times: it is fetched again whole, because the computer finds a line by its time. A [kept] chat is not read: the
 * person deleted it, or the phone has lines in it the computer does not hold yet. A [phone] chat began on the phone: it
 * is never read whole and replaced, but the lines the computer added after the ones the phone sent are read and follow
 * them.
 */
data class ChatOnCopy(
    val id: String,
    val title: String,
    val items: Int,
    val timed: Boolean = true,
    val kept: Boolean = false,
    val phone: Boolean = false,
)

/** One line of a chat of the computer, with its time as the computer gave it (empty when it gave none). */
class CopiedLine(
    val message: ChatMessage,
    val time: String,
)

/**
 * A chat of the computer. [lines] are the lines from position [from] on: with 0, they are the whole chat and
 * replace what the copy holds; with more, they continue what the copy holds, which must be exactly [from] lines.
 * A null [time] keeps the time the copy holds. [origin] is how the computer says the chat began (`computer`, `phone` or
 * `continued`). A chat the computer deleted has a [deletedAt] and no lines. The lines of a chat that began on the phone
 * only ever continue it (they are the computer's lines after the ones the phone sent): they never replace its own.
 */
class ChatUpdate(
    val id: String,
    val title: String,
    val time: String?,
    val from: Int,
    val lines: List<CopiedLine>,
    val origin: String = COMPUTER_ORIGIN,
    val deletedAt: String? = null,
)

/** The linked profile of the computer, whole: it replaces what the copy holds when it differs. */
class FactsUpdate(
    val token: String,
    val profile: MemoryFacts,
) {
    constructor(token: String, facts: List<MemoryFact>) : this(token, MemoryFacts(facts, null))
}

/**
 * Every chat of the computer, in the order it lists them: a chat of the copy that is not in it is removed, unless it
 * began on the phone and the computer has not taken it, or it was deleted on the phone and the computer has not taken
 * that.
 */
class ChatsUpdate(
    val token: String,
    val chats: List<ChatUpdate>,
)

/**
 * The dashboard of the computer: its document (none when it has none), the zone its days are in, and every
 * numbers answer it gave under the input it was counted for, and the Time tracker's days and weeks. What the copy
 * held of the numbers and of the Time tracker is replaced.
 */
class DashboardUpdate(
    val token: String,
    val zone: String,
    val document: DashboardDocument?,
    val numbers: List<Pair<DashboardInput, DashboardNumbers>>,
    val tracker: List<TimeTrackerPeriod> = emptyList(),
)

/**
 * Every suggestion of the computer, in the order it lists them (the newest first). What the copy held is replaced when
 * it differs.
 */
class SuggestionsUpdate(
    val token: String,
    val suggestions: List<Suggestion>,
)

/**
 * What one type of the sync has to write, and the [token] the computer gave for it. [write] runs in the transaction of
 * the whole sync, so a write that fails leaves the copy as it was.
 */
class TypeUpdate(
    val type: String,
    val token: String,
    val write: () -> Unit,
)

/**
 * One sync, whole. A part that is null did not change and is not touched. [computer] is the identity of the
 * computer it came from: the copy refuses it unless it is the copy's own computer. [resetMarker] is the marker
 * the computer gave in this sync, and [format] the version of its sync format.
 */
class CopyUpdate(
    val computer: String,
    val syncedAt: String,
    val resetMarker: String?,
    val suggestions: SuggestionsUpdate? = null,
    val types: List<TypeUpdate> = emptyList(),
    val format: Int = 0,
)

/** The copy is not what the update was made for: another computer was paired meanwhile, or two syncs ran at once. */
class CopyChanged : Exception("The copy changed while the sync ran.")
