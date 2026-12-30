package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.database.SyncRecord
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.MemoryLearned
import cf.construct.mobile.core.model.MemoryLink
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.TimeTrackerPeriod
import cf.construct.mobile.core.model.TrackerSpan
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.time.Instant

/** A [Construct] whose facts the test pushes and whose weeks of the Time tracker it sets, by Monday. */
class PushedMemory(
    scope: TestScope,
    initial: List<MemoryFact>,
    private val fake: FakeConstruct = FakeConstruct(scope.backgroundScope),
    links: List<MemoryLink> = emptyList(),
    learned: List<MemoryLearned> = emptyList(),
) : Construct by fake {
    val facts = MutableStateFlow<Outcome<MemoryFacts>>(Outcome.Ok(MemoryFacts(initial, 1, links, learned)))

    override val memoryFacts: Flow<Outcome<MemoryFacts>> = facts

    /** The weeks of the Time tracker the computer sent, by the date of their Monday. */
    val weeks = mutableMapOf<String, TimeTrackerPeriod>()

    private val writes = MutableStateFlow(0)

    override val dashboardChanges: Flow<Unit> = writes.map { }

    /** Says the dashboard was written, as the copy does after a sync and after its removal. */
    fun dashboardWritten() {
        writes.value++
    }

    /** The Mondays the holder asked for, in order. */
    val asked = mutableListOf<String>()

    override suspend fun getTimeTracker(
        span: TrackerSpan,
        start: String,
    ): Outcome<TimeTrackerPeriod> {
        asked += start
        return weeks[start]?.let { Outcome.Ok(it) } ?: Outcome.Failed("not sent")
    }

    fun put(facts: List<MemoryFact>) {
        this.facts.value = Outcome.Ok(MemoryFacts(facts, 2))
    }
}

/** The builders and the holder the Memory list tests share. */
@OptIn(ExperimentalCoroutinesApi::class)
abstract class MemoryTestBase {
    val now = Instant.parse("2026-01-10T08:00:00Z")

    fun thing(
        id: String,
        kind: String,
        name: String,
        space: String? = "work",
        status: String? = null,
        storedAt: String = "2026-01-10T07:00:00Z",
        summary: String? = null,
    ) = MemoryFact(
        id,
        kind,
        kind,
        buildJsonObject {
            put("name", name)
            if (status != null) put("status", status)
            if (summary != null) put("summary", summary)
        },
        storedAt,
        space = space,
    )

    fun commitment(
        id: String,
        owner: String,
        text: String,
        due: String? = null,
        done: Boolean = false,
        storedAt: String = "2026-01-10T07:00:00Z",
        kind: String? = null,
    ) = MemoryFact(
        id,
        "commitment",
        "commitment",
        buildJsonObject {
            put("text", text)
            if (due != null) put("due", due)
            if (kind != null) put("kind", kind)
            put("done", done)
        },
        storedAt,
        space = "work",
        owner = owner,
    )

    val profile =
        listOf(
            thing("p1", "project", "Glasshouse beta", status = "Active"),
            thing("p2", "project", "Construct onboarding", status = "Active"),
            thing("p3", "project", "Q1 roadmap", status = "Planning"),
            thing("c1", "person", "Priya Shah"),
            thing("s1", "person", "Sam", space = "personal"),
            thing("s2", "person", "Mia", space = "personal"),
            thing("s3", "project", "Marathon", space = "personal"),
        )

    fun TestScope.holderOf(
        pushed: PushedMemory,
        zone: String? = "UTC",
        at: Instant = now,
    ) = MemoryHolder(
        pushed,
        backgroundScope,
        { SyncRecord(zone = zone) },
        { at },
        UnconfinedTestDispatcher(testScheduler),
    )

    fun TestScope.holder(facts: List<MemoryFact> = profile): Pair<MemoryHolder, PushedMemory> {
        val pushed = PushedMemory(this, facts)
        val holder = holderOf(pushed)
        runCurrent()
        return holder to pushed
    }
}
