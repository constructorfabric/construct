package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.database.SyncRecord
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.MemoryLearned
import cf.construct.mobile.core.model.MemoryLink
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.valueOrNull
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.datetime.DateTimeUnit
import kotlinx.datetime.TimeZone
import kotlinx.datetime.isoDayNumber
import kotlinx.datetime.minus
import kotlinx.datetime.toLocalDateTime
import kotlin.time.Clock
import kotlin.time.Instant

/**
 * Watches the things of [construct] and turns what it gets, with the person's choice of tab and search, into
 * one [MemoryState]. It is plain common Kotlin with no Android type, so the Android screen and
 * the iPhone screen watch the same class.
 *
 * The things are a stream, so a change in the copy shows by itself. A [Construct] reports a failed read
 * as [Outcome.Failed] and goes on, so the holder does not catch: the failure shows beside the things
 * already on screen, and the next good read clears it. Call [refresh], [chooseKind] and [search] and run
 * [scope] on one thread, the main one: the newest watch wins because a refresh cancels the
 * watch before it, and that holds only without a second thread in between.
 *
 * @param scope where the watch runs; the screen's owner cancels it.
 * Days are cut as the computer cuts them: in the time zone it sent with the copy ([record]), or the phone's own
 * when the copy has none or one the phone does not know. The things of Work and Personal are in one list.
 *
 * @param record what the copy remembers: the computer's time zone.
 * @param now the time, for "overdue" and "2 h ago".
 * @param storage where [record] is read.
 */
class MemoryHolder(
    private val construct: Construct,
    private val scope: CoroutineScope,
    private val record: () -> SyncRecord,
    private val now: () -> Instant,
    private val storage: CoroutineDispatcher,
) {
    /** For Swift, which sees no default arguments: the clock of the phone, and the default dispatcher for storage. */
    constructor(construct: Construct, scope: CoroutineScope, record: () -> SyncRecord) :
        this(construct, scope, record, { Clock.System.now() }, Dispatchers.Default)

    /** For a holder with no copy behind it: the days are the phone's own, and nothing is read from storage. */
    constructor(construct: Construct, scope: CoroutineScope) :
        this(construct, scope, { SyncRecord() }, { Clock.System.now() }, Dispatchers.Unconfined)

    private var watching: Job? = null
    private var loading = true
    private var failure: String? = null
    private var facts: List<MemoryFact> = emptyList()
    private var book = Book(emptyList())

    /** What the Time tracker counted last week and this week, or null while it cannot say. */
    private var tracked: Tracked? = null
    private var links: List<MemoryLink> = emptyList()
    private var learned: List<MemoryLearned> = emptyList()

    /** The ids of the open pages, the newest last. */
    private var pages: List<String> = emptyList()
    private var chosenKind: String? = null
    private var searchText = ""
    private var zone: TimeZone = TimeZone.currentSystemDefault()
    private val mutableState = MutableStateFlow(MemoryState())
    val state: StateFlow<MemoryState> = mutableState.asStateFlow()

    init {
        refresh()
    }

    /**
     * Starts the watch again, to read at once. The things stay on screen while it runs, and a watch
     * still running is dropped, so the newest watch is the one that shows.
     */
    fun refresh() {
        watching?.cancel()
        loading = true
        failure = null
        publish()
        watching =
            scope.launch {
                launch { followTheTracker() }
                construct.memoryFacts.collect { read ->
                    loading = false
                    when (read) {
                        is Outcome.Ok -> {
                            zone = zoneOf(remembered()?.zone)
                            facts = read.value.facts
                            links = read.value.links
                            learned = read.value.learned
                            book = Book(facts, links, tracked, learned)
                            failure = null
                        }

                        is Outcome.Failed -> {
                            failure = read.error
                        }
                    }
                    publish()
                }
            }
    }

    /**
     * Reads last week and this week of the Time tracker on each change of the dashboard, as the computer's Memory
     * page does, so that the work projects, products and activities are the ones it counted. A week the computer
     * did not send counts as no time; when it sent neither, the last good read stays, unless the copy is of no
     * computer any more: after an unpairing nothing of the old computer is shown.
     */
    private suspend fun followTheTracker() {
        construct.dashboardChanges.collect {
            val record = remembered()
            val today = now().toLocalDateTime(zoneOf(record?.zone)).date
            val monday = today.minus(today.dayOfWeek.isoDayNumber - 1, DateTimeUnit.DAY)
            val last = construct.getTimeTracker(TrackerSpan.WEEK, monday.minus(1, DateTimeUnit.WEEK).toString())
            val current = construct.getTimeTracker(TrackerSpan.WEEK, monday.toString())
            val sent = last is Outcome.Ok || current is Outcome.Ok
            val unpaired = record != null && record.computer == null
            if (sent || unpaired) {
                tracked = if (sent) trackedOf(last.valueOrNull(), current.valueOrNull()) else null
                book = Book(facts, links, tracked, learned)
                publish()
            }
        }
    }

    /**
     * Shows the things of the tab [kind] alone, or those of every tab when it is null; the search stays. A kind with
     * no tab is ignored.
     */
    fun chooseKind(kind: String?) {
        if (kind != null && book.tabs().none { it.kind == kind }) return
        chosenKind = kind
        publish()
    }

    /** Lists the things of the chosen kind, or of every kind, whose name, summary or status holds [text] (any case). */
    fun search(text: String) {
        searchText = text
        publish()
    }

    /** What the copy remembers, or null when it cannot be read (a damaged file, a full disk). */
    @Suppress("TooGenericExceptionCaught")
    private suspend fun remembered(): SyncRecord? =
        try {
            withContext(storage) { record() }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            null
        }

    /** Opens the page of the thing [id]; from a page it opens one over it. An id that is no thing is ignored. */
    fun openThing(id: String) {
        if (book.things.none { it.factId == id } || pages.lastOrNull() == id) return
        pages = pages + id
        publish()
    }

    /** Goes back one page, to the list from the first. Does nothing when no page is open. */
    fun back() {
        if (pages.isEmpty()) return
        pages = pages.dropLast(1)
        publish()
    }

    /**
     * Keeps the first [depth] pages open and closes the ones above them, as a navigation stack does when the person
     * goes back several pages at once; 0 goes back to the list. A depth at or above what is open changes nothing.
     */
    fun backTo(depth: Int) {
        if (depth >= pages.size) return
        pages = pages.take(depth.coerceAtLeast(0))
        publish()
    }

    private fun publish() {
        // A page whose thing is gone (forgotten on the computer) closes; the other open pages stay.
        pages = pages.filter { id -> book.things.any { it.factId == id } }
        val profile = MemoryFacts(facts, null, links, learned)
        val opened =
            pages.map { id ->
                val thing = book.things.first { it.factId == id }
                val part = book.part(thing)?.page(thing.entityKind, trackerOnly = id.startsWith(TRACKED_ONLY))
                thingPage(thing, profile, now(), zone, part)
            }
        val below =
            pages.getOrNull(pages.size - 2)?.let { id ->
                book.things.firstOrNull { it.factId == id }?.let { PageBelow(it.entityKind, it.spaceOfThing()) }
            }
        val tabs = book.tabs()
        // A chosen kind that is gone (its last thing was forgotten) gives way to every kind.
        val kind = tabs.firstOrNull { it.kind == chosenKind }?.kind
        mutableState.value =
            MemoryState(
                loading = loading,
                facts = facts,
                failure = failure,
                tabs = tabs,
                kind = kind,
                search = searchText,
                sections = book.sections(kind, searchText, now(), zone),
                nothingLearned = !loading && failure == null && book.things.isEmpty(),
                pages = opened,
                below = below,
                overdue = book.overdue(now(), zone),
            )
    }
}

/** A zone the phone does not know is the phone's own. */
private fun zoneOf(name: String?): TimeZone =
    name?.let { runCatching { TimeZone.of(it) }.getOrNull() } ?: TimeZone.currentSystemDefault()
