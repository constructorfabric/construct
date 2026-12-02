package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.Outcome
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.datetime.TimeZone
import kotlin.time.Clock
import kotlin.time.Instant

/**
 * Watches the things of [construct] and turns what it gets, with the person's choice of space, tab and
 * search, into one [MemoryState]. It is plain common Kotlin with no Android type, so the Android screen and
 * the iPhone screen watch the same class.
 *
 * The things are a stream, so a change in the copy shows by itself. A [Construct] reports a failed read
 * as [Outcome.Failed] and goes on, so the holder does not catch: the failure shows beside the things
 * already on screen, and the next good read clears it. Call [refresh], [chooseSpace], [chooseKind] and
 * [search] and run [scope] on one thread, the main one: the newest watch wins because a refresh cancels the
 * watch before it, and that holds only without a second thread in between.
 *
 * @param scope where the watch runs; the screen's owner cancels it.
 * @param now the time, for "overdue" and "2 h ago".
 * @param zone the time zone of the person's days.
 */
class MemoryHolder(
    private val construct: Construct,
    private val scope: CoroutineScope,
    private val now: () -> Instant,
    private val zone: TimeZone,
) {
    /** For Swift, which sees no default arguments: the clock and the time zone of the phone. */
    constructor(construct: Construct, scope: CoroutineScope) :
        this(construct, scope, { Clock.System.now() }, TimeZone.currentSystemDefault())

    private var watching: Job? = null
    private var loading = true
    private var failure: String? = null
    private var facts: List<MemoryFact> = emptyList()
    private var book = Book(emptyList())
    private var space = MemorySpace.WORK
    private var chosenKind: String? = null
    private var searchText = ""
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
                construct.memoryFacts.collect { read ->
                    loading = false
                    when (read) {
                        is Outcome.Ok -> {
                            facts = read.value.facts
                            book = Book(facts)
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

    /** Shows Work or Personal, on the first tab it has; the search is cleared. */
    fun chooseSpace(space: MemorySpace) {
        this.space = space
        chosenKind = null
        searchText = ""
        publish()
    }

    /** Opens the tab of [kind] of the space, and clears the search. A kind the space has no tab for is ignored. */
    fun chooseKind(kind: String) {
        if (book.tabs(space).none { it.kind == kind }) return
        chosenKind = kind
        searchText = ""
        publish()
    }

    /** Lists the things of the open tab whose name holds [text], in any case. */
    fun search(text: String) {
        searchText = text
        publish()
    }

    private fun publish() {
        val tabs = book.tabs(space)
        // A chosen tab that is gone (its last thing was forgotten) gives way to the first one.
        val kind = tabs.firstOrNull { it.kind == chosenKind }?.kind ?: tabs.firstOrNull()?.kind
        val time = now()
        val rows =
            if (kind == null) {
                emptyList()
            } else {
                book.things(space, kind, searchText).map { book.row(it, time, zone) }
            }
        mutableState.value =
            MemoryState(
                loading = loading,
                facts = facts,
                failure = failure,
                space = space,
                tabs = tabs,
                kind = kind,
                search = searchText,
                rows = rows,
                nothingLearned = !loading && failure == null && book.things.isEmpty(),
            )
    }
}
