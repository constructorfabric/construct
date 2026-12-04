package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.database.SyncRecord
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.TimeTrackerPeriod
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.datetime.TimeZone
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Instant

@OptIn(ExperimentalCoroutinesApi::class)
class MemoryTabsTest {
    private val now = Instant.parse("2026-01-10T08:00:00Z")

    private fun thing(
        id: String,
        kind: String,
        name: String,
        space: String? = "work",
        status: String? = null,
        storedAt: String = "2026-01-10T07:00:00Z",
    ) = MemoryFact(
        id,
        kind,
        kind,
        buildJsonObject {
            put("name", name)
            if (status != null) put("status", status)
        },
        storedAt,
        space = space,
    )

    private fun commitment(
        id: String,
        owner: String,
        text: String,
        due: String? = null,
        done: Boolean = false,
        storedAt: String = "2026-01-10T07:00:00Z",
    ) = MemoryFact(
        id,
        "commitment",
        "commitment",
        buildJsonObject {
            put("text", text)
            if (due != null) put("due", due)
            put("done", done)
        },
        storedAt,
        space = "work",
        owner = owner,
    )

    private val profile =
        listOf(
            thing("p1", "project", "Glasshouse beta", status = "Active"),
            thing("p2", "project", "Construct Browser onboarding", status = "Active"),
            thing("p3", "project", "Q1 roadmap", status = "Planning"),
            thing("c1", "person", "Priya Shah"),
            thing("s1", "person", "Sam", space = "personal"),
            thing("s2", "person", "Mia", space = "personal"),
            thing("s3", "project", "Marathon", space = "personal"),
        )

    private class Pushed(
        scope: TestScope,
        initial: List<MemoryFact>,
        private val fake: FakeConstruct = FakeConstruct(scope.backgroundScope),
    ) : Construct by fake {
        val facts = MutableStateFlow<Outcome<MemoryFacts>>(Outcome.Ok(MemoryFacts(initial, 1)))

        override val memoryFacts: Flow<Outcome<MemoryFacts>> = facts

        /** The current week of the Time tracker; not sent unless a test puts one. */
        var week: Outcome<TimeTrackerPeriod> = Outcome.Failed("not sent")

        override suspend fun getTimeTracker(
            span: TrackerSpan,
            start: String,
        ): Outcome<TimeTrackerPeriod> = week

        fun put(facts: List<MemoryFact>) {
            this.facts.value = Outcome.Ok(MemoryFacts(facts, 2))
        }
    }

    private fun TestScope.holderOf(
        pushed: Pushed,
        zone: String? = "UTC",
        at: Instant = now,
    ) = MemoryHolder(
        pushed,
        backgroundScope,
        { SyncRecord(zone = zone) },
        { at },
        UnconfinedTestDispatcher(testScheduler),
    )

    private fun TestScope.holder(facts: List<MemoryFact> = profile): Pair<MemoryHolder, Pushed> {
        val pushed = Pushed(this, facts)
        val holder = holderOf(pushed)
        runCurrent()
        return holder to pushed
    }

    @Test
    fun theWorkProjectsAndActivitiesAreTheOnesTheTimeTrackerCountedThisWeekUnderItsNames() =
        runTest {
            val pushed =
                Pushed(
                    this,
                    listOf(
                        thing("p1", "project", "atlas", status = "Active"),
                        thing("p2", "project", "Old idea"),
                        thing("a1", "activity", "Planning"),
                        thing("h1", "project", "Garden", space = "personal"),
                    ),
                )
            pushed.week =
                Outcome.Ok(
                    TimeTrackerPeriod(
                        TrackerSpan.WEEK,
                        "2026-01-05",
                        90,
                        3,
                        emptyList(),
                        listOf(
                            TrackerTask("Plan", "", "Planning", "", "Atlas", 60, 1),
                            TrackerTask("Size", "", "Market analysis", "", "Bravo", 20, 1),
                            TrackerTask("Other tasks", "", "Other", "", "Bravo", 10, 1),
                        ),
                    ),
                )
            val holder = holderOf(pushed)
            runCurrent()

            val state = holder.state.value
            assertEquals(listOf(MemoryTab("project", 2), MemoryTab("activity", 2)), state.tabs)
            // The profile's "atlas" takes the tracker's name and keeps its status; "Old idea" was not worked on.
            assertEquals(listOf("Atlas" to "Active", "Bravo" to ""), state.rows.map { it.name to it.status })
            holder.chooseKind("activity")
            assertEquals(
                listOf("Market analysis", "Planning"),
                holder.state.value.rows
                    .map { it.name },
            )
            // A thing the profile lacks has no page.
            holder.openThing("time-tracker:activity:Market analysis")
            assertNull(holder.state.value.page)
            holder.chooseSpace(MemorySpace.PERSONAL)
            assertEquals(
                listOf("Garden"),
                holder.state.value.rows
                    .map { it.name },
            )
        }

    @Test
    fun workOpensOnItsFirstTabWithTheCountsOfEachKind() =
        runTest {
            val (holder, _) = holder()

            val state = holder.state.value
            assertFalse(state.loading)
            assertEquals(MemorySpace.WORK, state.space)
            assertEquals(listOf(MemoryTab("project", 3), MemoryTab("person", 1)), state.tabs)
            assertEquals("project", state.kind)
            assertEquals(
                listOf("Construct Browser onboarding", "Glasshouse beta", "Q1 roadmap"),
                state.rows.map { it.name },
            )
        }

    @Test
    fun personalHasItsOwnTabsInTheOrderOfTheComputersPage() =
        runTest {
            val (holder, _) = holder()

            holder.chooseSpace(MemorySpace.PERSONAL)

            val state = holder.state.value
            assertEquals(listOf(MemoryTab("person", 2), MemoryTab("project", 1)), state.tabs)
            assertEquals("person", state.kind)
            assertEquals(listOf("Mia", "Sam"), state.rows.map { it.name })
        }

    @Test
    fun aThingWithNoSpaceCountsAsWork() =
        runTest {
            val (holder, _) = holder(listOf(thing("x", "product", "Browser", space = null)))

            assertEquals(listOf(MemoryTab("product", 1)), holder.state.value.tabs)
            holder.chooseSpace(MemorySpace.PERSONAL)
            assertTrue(
                holder.state.value.tabs
                    .isEmpty(),
            )
            assertNull(holder.state.value.kind)
            assertTrue(
                holder.state.value.rows
                    .isEmpty(),
            )
        }

    @Test
    fun aKindWithoutTabsAndAnEntryOfAThingAreNotCounted() =
        runTest {
            val (holder, _) = holder(profile + commitment("k1", "p1", "Send it") + thing("m", "me", "Me"))

            assertEquals(listOf(MemoryTab("project", 3), MemoryTab("person", 1)), holder.state.value.tabs)
        }

    @Test
    fun chosenTabListsItsKindAndAnUnknownTabIsIgnored() =
        runTest {
            val (holder, _) = holder()

            holder.chooseKind("person")
            assertEquals("person", holder.state.value.kind)
            assertEquals(
                listOf("Priya Shah"),
                holder.state.value.rows
                    .map { it.name },
            )

            holder.chooseKind("team")
            assertEquals("person", holder.state.value.kind)
        }

    @Test
    fun searchKeepsTheThingsWhoseNameHoldsTheTextInAnyCase() =
        runTest {
            val (holder, _) = holder()

            holder.search("  ONBOARD ")

            assertEquals(
                listOf("Construct Browser onboarding"),
                holder.state.value.rows
                    .map { it.name },
            )
            assertEquals("  ONBOARD ", holder.state.value.search)
            // The counts of the tabs do not follow the search.
            assertEquals(
                3,
                holder.state.value.tabs
                    .first()
                    .count,
            )

            holder.search("zzz")
            assertTrue(
                holder.state.value.rows
                    .isEmpty(),
            )

            holder.search("")
            assertEquals(3, holder.state.value.rows.size)
        }

    @Test
    fun searchSearchesOnlyTheOpenKindAndIsClearedByAnotherTabOrSpace() =
        runTest {
            val (holder, _) = holder()
            holder.search("priya")
            assertTrue(
                holder.state.value.rows
                    .isEmpty(),
            )

            holder.chooseKind("person")
            assertEquals("", holder.state.value.search)
            assertEquals(1, holder.state.value.rows.size)

            holder.search("x")
            holder.chooseSpace(MemorySpace.PERSONAL)
            assertEquals("", holder.state.value.search)
        }

    @Test
    fun aRowShowsStatusTheEarliestOpenItemAndTheLastChange() =
        runTest {
            val facts =
                listOf(
                    thing("p1", "project", "Onboarding", status = "Active", storedAt = "2026-01-10T06:00:00Z"),
                    commitment("a", "p1", "Later one", due = "2026-02-01"),
                    commitment("b", "p1", "Send the script", due = "2026-01-08", storedAt = "2026-01-09T08:00:00Z"),
                    commitment(
                        "c",
                        "p1",
                        "Done one",
                        due = "2026-01-01",
                        done = true,
                        storedAt = "2026-01-10T07:30:00Z",
                    ),
                    commitment("d", "p1", "No day"),
                )
            val (holder, _) = holder(facts)

            val row =
                holder.state.value.rows
                    .single()
            assertEquals("Active", row.status)
            assertEquals(MemoryNext("Send the script", "2026-01-08", DueTone.OVERDUE, -2), row.next)
            assertEquals("2026-01-10T07:30:00Z", row.changedAt)
            assertEquals(Ago(AgoUnit.MINUTES, 30), row.changed)
        }

    @Test
    fun anItemWithNoDayComesAfterOnesWithADayAndAThingWithNoOpenItemHasNone() =
        runTest {
            val facts =
                listOf(
                    thing("p1", "project", "A"),
                    commitment("x", "p1", "No day"),
                    commitment("y", "p1", "Today", due = "2026-01-10"),
                    thing("p2", "project", "B"),
                    commitment("z", "p2", "Done", done = true),
                )
            val (holder, _) = holder(facts)

            val rows = holder.state.value.rows
            assertEquals(MemoryNext("Today", "2026-01-10", DueTone.SOON, 0), rows[0].next)
            assertNull(rows[1].next)
        }

    @Test
    fun theDueToneIsSoonUpToTwoDaysAndLaterAfter() =
        runTest {
            val facts =
                listOf(
                    thing("p1", "project", "A"),
                    commitment("x", "p1", "In two", due = "2026-01-12"),
                    thing("p2", "project", "B"),
                    commitment("y", "p2", "In three", due = "2026-01-13"),
                )
            val (holder, _) = holder(facts)

            assertEquals(
                DueTone.SOON,
                holder.state.value.rows[0]
                    .next
                    ?.tone,
            )
            assertEquals(
                DueTone.LATER,
                holder.state.value.rows[1]
                    .next
                    ?.tone,
            )
        }

    @Test
    fun aPersonShowsWhatTheyDoInPlaceOfAStatus() =
        runTest {
            val person =
                MemoryFact(
                    "c1",
                    "person",
                    "person",
                    buildJsonObject {
                        put("name", "Ivan")
                        put("profession", "Running coach")
                    },
                    "2026-01-10T07:00:00Z",
                    space = "personal",
                )
            val (holder, _) = holder(listOf(person))
            holder.chooseSpace(MemorySpace.PERSONAL)

            assertEquals(
                "Running coach",
                holder.state.value.rows
                    .single()
                    .status,
            )
        }

    @Test
    fun anEmptyCopyIsLoadingFirstThenSaysNothingIsLearned() =
        runTest {
            val pushed = Pushed(this, emptyList())
            val holder = holderOf(pushed)
            assertTrue(holder.state.value.loading)
            assertFalse(holder.state.value.nothingLearned)

            runCurrent()

            assertFalse(holder.state.value.loading)
            assertTrue(holder.state.value.nothingLearned)
        }

    @Test
    fun aChangeInTheCopyShowsAndATabWhoseLastThingWentGivesWayToTheFirst() =
        runTest {
            val (holder, pushed) = holder()
            holder.chooseKind("person")

            pushed.put(profile.filter { it.factId != "c1" })
            runCurrent()

            val state = holder.state.value
            assertEquals(listOf(MemoryTab("project", 3)), state.tabs)
            assertEquals("project", state.kind)
        }

    @Test
    fun theTabAndSearchStayWhenTheCopyChanges() =
        runTest {
            val (holder, pushed) = holder()
            holder.chooseKind("person")

            pushed.put(profile + thing("c2", "person", "Daniel"))
            runCurrent()

            assertEquals("person", holder.state.value.kind)
            assertEquals(
                listOf("Daniel", "Priya Shah"),
                holder.state.value.rows
                    .map { it.name },
            )
        }

    @Test
    fun aFailedFirstReadSaysWhyAndNotThatNothingIsLearned() =
        runTest {
            val pushed = Pushed(this, emptyList())
            pushed.facts.value = Outcome.Failed("offline")
            val holder = holderOf(pushed)
            runCurrent()

            val state = holder.state.value
            assertFalse(state.loading)
            assertEquals("offline", state.failure)
            assertFalse(state.nothingLearned)
        }

    @Test
    fun theWorkTabsFollowTheOrderOfTheComputersPage() =
        runTest {
            val kinds = listOf("partner", "customer", "person", "competitor", "team", "activity", "product", "project")
            val (holder, _) = holder(kinds.mapIndexed { i, kind -> thing("k$i", kind, "Name $i") })

            assertEquals(
                listOf("project", "product", "activity", "team", "competitor", "person", "customer", "partner"),
                holder.state.value.tabs
                    .map { it.kind },
            )
        }

    @Test
    fun theDueDayFollowsTheTimeZoneOfTheComputer() =
        runTest {
            // 23:30 UTC on 10 Jan is 11 Jan in the computer's Tokyo: a task due on 11 Jan is due today there.
            val late = Instant.parse("2026-01-10T23:30:00Z")
            val facts =
                listOf(
                    thing("p1", "project", "A", storedAt = "2026-01-10T23:00:00Z"),
                    commitment("x", "p1", "Send", due = "2026-01-11"),
                )
            val pushed = Pushed(this, facts)
            val tokyo = holderOf(pushed, zone = "Asia/Tokyo", at = late)
            val utc = holderOf(pushed, zone = "UTC", at = late)
            runCurrent()

            assertEquals(
                0,
                tokyo.state.value.rows
                    .single()
                    .next
                    ?.dueInDays,
            )
            assertEquals(
                1,
                utc.state.value.rows
                    .single()
                    .next
                    ?.dueInDays,
            )
        }

    @Test
    fun aCopyWithNoZoneOrAnUnknownOneUsesTheDaysOfThePhone() =
        runTest {
            val facts = listOf(thing("p1", "project", "A"), commitment("x", "p1", "Send", due = "2026-01-10"))
            val unknown = holderOf(Pushed(this, facts), zone = "Not/AZone")
            val none = holderOf(Pushed(this, facts), zone = null)
            runCurrent()

            // Both fall back to the phone's zone, so they cut the day the same way.
            assertEquals(
                none.state.value.rows
                    .single()
                    .next,
                unknown.state.value.rows
                    .single()
                    .next,
            )
            assertEquals(
                none.state.value.rows
                    .single()
                    .changed,
                unknown.state.value.rows
                    .single()
                    .changed,
            )
        }

    @Test
    fun theFirstGoodReadOpensPersonalWhenWorkHasNothing() =
        runTest {
            val (holder, pushed) = holder(profile.filter { it.space == "personal" })

            assertEquals(MemorySpace.PERSONAL, holder.state.value.space)
            assertEquals("person", holder.state.value.kind)

            // Only the first read chooses: a later change that brings work things stays on Personal.
            pushed.put(profile)
            runCurrent()
            assertEquals(MemorySpace.PERSONAL, holder.state.value.space)
        }

    @Test
    fun aSpaceTheyChoseIsNotReplacedByTheFirstRead() =
        runTest {
            val pushed = Pushed(this, emptyList())
            pushed.facts.value = Outcome.Failed("offline")
            val holder = holderOf(pushed)
            runCurrent()
            holder.chooseSpace(MemorySpace.WORK)

            pushed.put(profile.filter { it.space == "personal" })
            runCurrent()

            assertEquals(MemorySpace.WORK, holder.state.value.space)
        }

    @Test
    fun theOldFactsOfAComputerWithoutAProfileAreListedByTheirKinds() =
        runTest {
            val facts =
                listOf(
                    legacy("f1", "identity", "Priya Shah"),
                    legacy("f2", "skill", "Kotlin"),
                    legacy("f3", "skill", "Swift"),
                )
            val (holder, _) = holder(facts)

            val state = holder.state.value
            assertFalse(state.nothingLearned)
            assertEquals(listOf(MemoryTab("identity", 1), MemoryTab("skill", 2)), state.tabs)
            holder.chooseKind("skill")
            assertEquals(
                listOf("Kotlin", "Swift"),
                holder.state.value.rows
                    .map { it.name },
            )
        }

    private fun legacy(
        id: String,
        kind: String,
        text: String,
    ) = MemoryFact(id, kind, kind, kotlinx.serialization.json.JsonPrimitive(text), "2026-01-10T07:00:00Z")

    @Test
    fun agoFollowsTheSteps() {
        fun at(time: String) = ago(Instant.parse(time), now, TimeZone.UTC)
        assertEquals(Ago(AgoUnit.NOW), at("2026-01-10T07:59:40Z"))
        assertEquals(Ago(AgoUnit.MINUTES, 5), at("2026-01-10T07:55:00Z"))
        assertEquals(Ago(AgoUnit.HOURS, 2), at("2026-01-10T05:30:00Z"))
        assertEquals(Ago(AgoUnit.YESTERDAY), at("2026-01-09T05:00:00Z"))
        assertEquals(Ago(AgoUnit.DAYS, 3), at("2026-01-07T09:00:00Z"))
        assertEquals(Ago(AgoUnit.LAST_WEEK), at("2026-01-01T09:00:00Z"))
        assertEquals(Ago(AgoUnit.WEEKS, 3), at("2025-12-19T09:00:00Z"))
        assertEquals(Ago(AgoUnit.DATE, date = "2025-09-01"), at("2025-09-01T09:00:00Z"))
    }
}
