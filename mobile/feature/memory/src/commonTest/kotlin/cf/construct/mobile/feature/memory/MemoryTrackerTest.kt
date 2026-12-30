package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.database.SyncRecord
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.MemoryLink
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.TimeTrackerPeriod
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Instant

@OptIn(ExperimentalCoroutinesApi::class)
class MemoryTrackerTest : MemoryTestBase() {
    private fun week(
        start: String,
        vararg tasks: TrackerTask,
    ) = TimeTrackerPeriod(TrackerSpan.WEEK, start, tasks.sumOf { it.minutes }, tasks.size, emptyList(), tasks.toList())

    private fun work(
        name: String,
        project: String,
        activity: String,
        minutes: Int,
        product: String = "",
    ) = TrackerTask(name, product, activity, "", project, minutes, 1)

    /** A holder at the 10th of January, a Saturday, whose weeks begin on 5 January and 29 December. */
    private fun TestScope.counting(
        facts: List<MemoryFact>,
        last: List<TrackerTask>,
        current: List<TrackerTask>,
    ): Pair<MemoryHolder, PushedMemory> {
        val pushed = PushedMemory(this, facts)
        pushed.weeks["2025-12-29"] = week("2025-12-29", *last.toTypedArray())
        pushed.weeks["2026-01-05"] = week("2026-01-05", *current.toTypedArray())
        val holder = holderOf(pushed)
        runCurrent()
        return holder to pushed
    }

    @Test
    fun aPersonalThingTheTimeTrackerCountsUnderItsNameShowsOnce() =
        runTest {
            val (holder, _) =
                counting(
                    listOf(thing("g1", "project", "Garden", space = "personal")),
                    last = emptyList(),
                    current = listOf(work("Dig", "Garden", "Planting", 30)),
                )

            holder.chooseKind("project")
            val rows = holder.state.value.rows
            assertEquals(listOf("Garden"), rows.map { it.name })
            assertEquals("g1", rows.single().id)
            assertEquals(TrackedWeeks(thisWeek = 30, lastWeek = 0), rows.single().weeks)
        }

    @Test
    fun anOverdueItemCountsOnTheTabThoughTheTimeTrackerHidesItsThing() =
        runTest {
            val (holder, _) =
                counting(
                    listOf(
                        thing("a1", "project", "Atlas"),
                        commitment("c1", "a1", "Send the plan", due = "2026-01-05"),
                    ),
                    last = emptyList(),
                    current = listOf(work("Size", "Bravo", "Market analysis", 15)),
                )

            // The Time tracker did not count Atlas, so the list leaves it out; its overdue item still counts.
            val state = holder.state.value
            assertTrue(state.rows.none { it.name == "Atlas" })
            assertEquals(1, state.overdue)
        }

    @Test
    fun theHolderReadsLastWeekAndThisWeekInTheZoneOfTheComputer() =
        runTest {
            val (_, pushed) = counting(profile, emptyList(), emptyList())
            assertEquals(listOf("2025-12-29", "2026-01-05"), pushed.asked.take(2))

            // 23:30 UTC on Sunday 11 Jan is Monday 12 Jan in Tokyo: its weeks begin on 12 Jan and 5 Jan.
            val tokyo = PushedMemory(this, profile)
            holderOf(tokyo, zone = "Asia/Tokyo", at = Instant.parse("2026-01-11T23:30:00Z"))
            runCurrent()
            assertEquals(listOf("2026-01-05", "2026-01-12"), tokyo.asked.take(2))
        }

    @Test
    fun aRowSaysTheTimeOfEachWeekAndOnlyAThingTheProfileLacksShowsItsTasksAndLinks() =
        runTest {
            val (holder, _) =
                counting(
                    listOf(thing("p1", "project", "atlas", status = "Active")),
                    last = listOf(work("Plan", "Atlas", "Planning", 30), work("Size", "Bravo", "Market analysis", 15)),
                    current =
                        listOf(
                            work("Plan", "Atlas", "Planning", 60),
                            work("Draft", "Atlas", "Writing", 20),
                            work("Size", "Bravo", "Market analysis", 5),
                        ),
                )

            holder.chooseKind("project")
            val atlas =
                holder.state.value.rows
                    .first()
            assertEquals("Atlas", atlas.name)
            assertEquals(TrackedWeeks(thisWeek = 80, lastWeek = 30), atlas.weeks)
            // The profile has the project, so its card keeps to what the profile says; the page lists the tasks.
            assertNull(atlas.peek)
            assertFalse(atlas.trackerOnly)

            val bravo =
                holder.state.value.rows
                    .last()
            assertEquals("Bravo", bravo.name)
            assertEquals(TrackedWeeks(thisWeek = 5, lastWeek = 15), bravo.weeks)
            assertTrue(bravo.trackerOnly)
            assertEquals(
                TrackedPeek(
                    tasks = listOf("Size"),
                    moreTasks = 0,
                    linked =
                        listOf(
                            TrackedLinks(
                                "activity",
                                listOf(TrackedLink("time-tracker:activity:Market analysis", "Market analysis", 20)),
                            ),
                        ),
                ),
                bravo.peek,
            )
        }

    @Test
    fun aCardShowsTheThreeLongestTasksAndLinksAndHowManyMoreThereAre() =
        runTest {
            val (holder, _) =
                counting(
                    emptyList(),
                    last = emptyList(),
                    current =
                        listOf(
                            work("A", "Atlas", "Planning", 10, "Construct"),
                            work("B", "Atlas", "Writing", 50, "Browser"),
                            work("C", "Atlas", "Testing", 40, "Cloud"),
                            work("D", "Atlas", "Coding", 30, "Edge"),
                            work("E", "Atlas", "Review", 20, "Cloud"),
                        ),
                )

            holder.chooseKind("project")
            val peek =
                holder.state.value.rows
                    .single()
                    .peek
            assertEquals(listOf("B", "C", "D"), peek?.tasks)
            assertEquals(2, peek?.moreTasks)
            val activities = peek?.linked?.first { it.kind == "activity" }
            assertEquals(listOf("Writing", "Testing", "Coding"), activities?.links?.map { it.name })
            assertEquals(2, activities?.more)
            val products = peek?.linked?.first { it.kind == "product" }
            assertEquals(
                listOf("Cloud" to 60, "Browser" to 50, "Edge" to 30),
                products?.links?.map {
                    it.name to
                        it.minutes
                },
            )
            assertEquals(1, products?.more)
        }

    @Test
    fun theWorkProductsAreTheOnesTheTimeTrackerCountedAndTheOthersAreHidden() =
        runTest {
            val (holder, _) =
                counting(
                    listOf(thing("d1", "product", "construct"), thing("d2", "product", "TestFlight")),
                    last = listOf(work("Plan", "Atlas", "Planning", 30, "Construct")),
                    current =
                        listOf(
                            work("Plan", "Atlas", "Planning", 20, "Browser"),
                            work("Free", "Atlas", "Planning", 5),
                        ),
                )

            assertEquals(
                listOf(MemoryTab("project", 1), MemoryTab("product", 2), MemoryTab("activity", 1)),
                holder.state.value.tabs,
            )
            holder.chooseKind("product")
            assertEquals(
                listOf("Browser", "Construct"),
                holder.state.value.rows
                    .map { it.name },
            )
            assertEquals(
                listOf("time-tracker:product:Browser", "d1"),
                holder.state.value.rows
                    .map { it.id },
            )
        }

    @Test
    fun thePageOfAThingOnlyTheTimeTrackerKnowsHasItsTasksLinksAndWeeksAndItsLinkedThingsOpen() =
        runTest {
            val (holder, _) =
                counting(
                    listOf(thing("a1", "activity", "planning")),
                    last = listOf(work("Plan", "Atlas", "Planning", 30, "Construct")),
                    current =
                        listOf(
                            work("Plan", "Atlas", "Planning", 60, "Construct"),
                            work("Mail", "Atlas", "Not classified", 10),
                        ),
                )

            holder.openThing("time-tracker:project:Atlas")

            val page = assertNotNull(holder.state.value.page)
            assertEquals("Atlas", page.name)
            assertTrue(page.rows.isEmpty() && page.actions.isEmpty() && page.related.isEmpty())
            val tracked = assertNotNull(page.tracked)
            assertTrue(tracked.trackerOnly)
            assertEquals(TrackedWeeks(thisWeek = 70, lastWeek = 30), tracked.weeks)
            assertEquals(
                listOf(
                    PageTrackedTask("Plan", 90, listOf("Planning", "Construct")),
                    PageTrackedTask("Mail", 10, listOf("Not classified")),
                ),
                tracked.tasks,
            )
            assertEquals(
                listOf(
                    TrackedLinks(
                        "activity",
                        listOf(TrackedLink("a1", "Planning", 90), TrackedLink(null, "Not classified", 10)),
                    ),
                    TrackedLinks("product", listOf(TrackedLink("time-tracker:product:Construct", "Construct", 90))),
                ),
                tracked.linked,
            )

            // The profile's own thing opens, and so does the Time tracker's: each over the one before.
            holder.openThing("a1")
            assertEquals(
                "Planning",
                holder.state.value.page
                    ?.name,
            )
            holder.back()
            holder.openThing("time-tracker:product:Construct")
            assertEquals(
                "Construct",
                holder.state.value.page
                    ?.name,
            )
        }

    @Test
    fun theProfilePageOfACountedThingGainsTheTasksAndDropsTheLinksItAlreadyListsThere() =
        runTest {
            val facts =
                listOf(
                    thing("p1", "project", "Atlas"),
                    thing("a1", "activity", "Planning"),
                    thing("t1", "team", "Platform"),
                )
            val pushed = PushedMemory(this, facts)
            pushed.facts.value =
                Outcome.Ok(
                    MemoryFacts(
                        facts,
                        1,
                        listOf(
                            MemoryLink("p1", "related_to", "a1", JsonObject(emptyMap())),
                            MemoryLink("p1", "related_to", "t1", JsonObject(emptyMap())),
                        ),
                    ),
                )
            pushed.weeks["2026-01-05"] = week("2026-01-05", work("Plan", "Atlas", "Planning", 45))
            val holder = holderOf(pushed)
            runCurrent()

            holder.openThing("p1")

            val page = assertNotNull(holder.state.value.page)
            val tracked = assertNotNull(page.tracked)
            assertFalse(tracked.trackerOnly)
            assertEquals(TrackedWeeks(thisWeek = 45, lastWeek = 0), tracked.weeks)
            assertEquals(
                listOf("Planning"),
                tracked.linked
                    .single()
                    .links
                    .map { it.name },
            )
            assertEquals(listOf("Platform"), page.related.map { it.name })
        }

    @Test
    fun aWeekTheComputerDidNotSendCountsAsNoTimeAndIfItSentNeitherTheProfileStands() =
        runTest {
            val only = PushedMemory(this, profile)
            only.weeks["2025-12-29"] = week("2025-12-29", work("Plan", "Atlas", "Planning", 30))
            val withLastWeek = holderOf(only)
            val none = holderOf(PushedMemory(this, profile))
            runCurrent()

            withLastWeek.chooseKind("project")
            none.chooseKind("project")
            // The personal project stays beside the one the Time tracker counted.
            val row =
                withLastWeek.state.value.rows
                    .single { it.name == "Atlas" }
            assertEquals(TrackedWeeks(thisWeek = 0, lastWeek = 30), row.weeks)
            assertEquals(
                profile.filter { it.entityKind == "project" }.size,
                none.state.value.rows.size,
            )
            assertNull(
                none.state.value.rows
                    .first()
                    .weeks,
            )
        }

    @Test
    fun whatTheTimeTrackerCountedStaysWhenItCannotBeReadAndGoesWithTheCopyOfTheComputer() =
        runTest {
            val pushed = PushedMemory(this, emptyList())
            pushed.weeks["2026-01-05"] = week("2026-01-05", work("Plan", "Atlas", "Planning", 30))
            var record: () -> SyncRecord = { SyncRecord(computer = "A", zone = "UTC") }
            val holder =
                MemoryHolder(pushed, backgroundScope, { record() }, { now }, UnconfinedTestDispatcher(testScheduler))
            runCurrent()

            fun names() =
                holder.state.value.rows
                    .map { it.name }
            assertEquals(listOf("Atlas", "Planning"), names())

            // The phone still has its computer, or cannot tell: the last good read stays.
            pushed.weeks.clear()
            pushed.dashboardWritten()
            runCurrent()
            assertEquals(listOf("Atlas", "Planning"), names())
            record = { error("the copy cannot be read") }
            pushed.dashboardWritten()
            runCurrent()
            assertEquals(listOf("Atlas", "Planning"), names())

            // The phone was unpaired, so the copy is of no computer.
            record = { SyncRecord() }
            pushed.dashboardWritten()
            runCurrent()
            assertEquals(emptyList(), names())
            assertTrue(holder.state.value.nothingLearned)
        }
}
