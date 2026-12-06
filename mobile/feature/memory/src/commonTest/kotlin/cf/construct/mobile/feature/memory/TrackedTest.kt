package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.ActivityTotal
import cf.construct.mobile.core.model.SessionGroup
import cf.construct.mobile.core.model.SessionSpan
import cf.construct.mobile.core.model.TimeTrackerPeriod
import cf.construct.mobile.core.model.TrackerSessions
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask
import kotlin.test.Test
import kotlin.test.assertEquals

class TrackedTest {
    private fun task(
        name: String,
        project: String,
        activity: String,
        minutes: Int,
        product: String = "",
        ticket: String = "No ticket",
    ) = TrackerTask(name, product, activity, ticket, project, minutes, 1)

    private fun week(
        start: String,
        vararg tasks: TrackerTask,
        byActivity: List<ActivityTotal> = emptyList(),
    ) = TimeTrackerPeriod(
        TrackerSpan.WEEK,
        start,
        tasks.sumOf {
            it.minutes
        },
        1,
        emptyList(),
        tasks.toList(),
        byActivity = byActivity,
    )

    @Test
    fun aTaskCountedInBothWeeksIsOneTaskWithTheTimeOfBothAndOfThisWeek() {
        val tracked =
            trackedOf(
                week("2025-12-29", task("Plan", "Atlas", "Planning", 30), task("Size", "Bravo", "Research", 15)),
                week("2026-01-05", task("Plan", "Atlas", "Planning", 60)),
            )

        assertEquals(
            listOf(
                TrackedTask("Plan", "Atlas", "Planning", "", "", minutes = 90, thisWeek = 60),
                TrackedTask("Size", "Bravo", "Research", "", "", minutes = 15, thisWeek = 0),
            ),
            tracked.tasks,
        )
        assertEquals(TrackedWeeks(thisWeek = 60, lastWeek = 30), tracked.weeksOf(PROJECT, "Atlas"))
        assertEquals(TrackedWeeks(thisWeek = 0, lastWeek = 15), tracked.weeksOf(ACTIVITY, "Research"))
    }

    @Test
    fun theTasksComeFromTheSessionsWhenTheListFoldedThem() {
        val folded = week("2026-01-05", task("Other tasks", "Atlas", "Other", 50))
        val key = listOf("Size the market", "Harbor app", "Research", "No ticket", "Atlas").joinToString("\u001f")
        val sessions =
            TrackerSessions(
                0,
                emptyList(),
                mapOf("task" to listOf(SessionGroup(key, listOf(SessionSpan(0, 0, 49, 50))))),
            )
        val tracked = trackedOf(null, folded.copy(sessions = sessions))

        assertEquals(
            listOf(TrackedTask("Size the market", "Atlas", "Research", "Harbor app", "", minutes = 50, thisWeek = 50)),
            tracked.tasks,
        )
        assertEquals(listOf("Harbor app"), tracked.names(PRODUCT))
        // The project's time is the list's, its folded row included.
        assertEquals(TrackedWeeks(thisWeek = 50, lastWeek = 0), tracked.weeksOf(PROJECT, "Atlas"))
    }

    @Test
    fun theNamesLeaveOutFoldedRowsAndNotClassifiedWork() {
        val tracked =
            trackedOf(
                null,
                week(
                    "2026-01-05",
                    task("Plan", "Atlas", "Planning", 30, "Construct"),
                    task("Mail", "No project", "Not classified", 10, "No product"),
                    task("Misc", "Atlas", "Other", 5),
                    task("Other tasks", "Bravo", "Folded", 8, "Folded"),
                ),
            )

        // A project whose tasks were all folded still counts; the folded row gives no activity or product.
        assertEquals(listOf("Atlas", "Bravo", "No project"), tracked.names(PROJECT))
        assertEquals(listOf("Other", "Planning"), tracked.names(ACTIVITY))
        assertEquals(listOf("Construct"), tracked.names(PRODUCT))
    }

    @Test
    fun namesOfAProductThatDifferOnlyInCaseAreOneProductInTheMostFrequentSpelling() {
        val tracked =
            trackedOf(
                week(
                    "2025-12-29",
                    task("A", "Atlas", "Planning", 10, "construct"),
                    task("B", "Atlas", "Planning", 10, "Construct"),
                ),
                week(
                    "2026-01-05",
                    task("C", "Atlas", "Planning", 10, "Construct"),
                    task("D", "Atlas", "Planning", 10, "tie"),
                ),
            )

        assertEquals(listOf("Construct", "tie"), tracked.names(PRODUCT))
        assertEquals(TrackedWeeks(thisWeek = 10, lastWeek = 20), tracked.weeksOf(PRODUCT, "Construct"))
    }

    @Test
    fun anActivityTakesTheTimeTheComputerTotalsForTasksTheFoldedListDidNotSend() {
        val tracked =
            trackedOf(
                null,
                week(
                    "2026-01-05",
                    task("Plan", "Atlas", "Planning", 30),
                    task("Other tasks", "Atlas", "Other", 40),
                    byActivity = listOf(ActivityTotal("Planning", 50, 3, 4), ActivityTotal("Writing", 20, 1, 1)),
                ),
            )

        assertEquals(listOf("Planning", "Writing"), tracked.names(ACTIVITY))
        assertEquals(TrackedWeeks(thisWeek = 50, lastWeek = 0), tracked.weeksOf(ACTIVITY, "Planning"))
    }

    @Test
    fun anActivityOfAWholeListTakesTheMinutesOfItsTasksAsTheComputersPageAddsThem() {
        val tracked =
            trackedOf(
                null,
                week(
                    "2026-01-05",
                    task("Plan", "Atlas", "Planning", 30),
                    task("Size", "Atlas", "Planning", 21),
                    byActivity = listOf(ActivityTotal("Planning", 50, 2, 2)),
                ),
            )

        assertEquals(TrackedWeeks(thisWeek = 51, lastWeek = 0), tracked.weeksOf(ACTIVITY, "Planning"))
    }

    private val linkedTracked =
        trackedOf(
            week("2025-12-29", task("Old", "Atlas", "Planning", 5)),
            week(
                "2026-01-05",
                task("Plan", "Atlas", "Planning", 40, "Construct", "AT-1"),
                task("Write", "Atlas", "Writing", 20),
                task("Mail", "Atlas", "Not classified", 10),
                task("Code", "Bravo", "Planning", 30, "Construct"),
                task("Peek", "Atlas", "Reading", 0),
            ),
        )

    private val ids = mapOf((ACTIVITY to "Planning") to "a1", (PROJECT to "Bravo") to "p2")

    private fun part(
        kind: String,
        name: String,
    ) = partOf(linkedTracked, kind, name) { linkKind, linkName -> ids[linkKind to linkName] }

    @Test
    fun aProjectHasItsTasksLongestFirstAndItsActivitiesAndProductsWithTimeAndNoneWithout() {
        val part = part(PROJECT, "Atlas")

        assertEquals(listOf("Plan", "Write", "Mail", "Old", "Peek"), part.tasks.map { it.name })
        assertEquals(
            listOf(
                TrackedLinks(
                    ACTIVITY,
                    listOf(
                        TrackedLink("a1", "Planning", 45),
                        TrackedLink(null, "Writing", 20),
                        TrackedLink(null, "Not classified", 10),
                    ),
                ),
                TrackedLinks(PRODUCT, listOf(TrackedLink(null, "Construct", 40))),
            ),
            part.linked,
        )
    }

    @Test
    fun anActivityIsLinkedToItsProjectsAndAProductToItsProjectsButNeverToAnActivity() {
        assertEquals(
            listOf(TrackedLinks(PROJECT, listOf(TrackedLink(null, "Atlas", 45), TrackedLink("p2", "Bravo", 30)))),
            part(ACTIVITY, "Planning").linked,
        )
        assertEquals(listOf(PROJECT), part(PRODUCT, "Construct").linked.map { it.kind })
        assertEquals(listOf(ACTIVITY, PRODUCT), part(PROJECT, "Bravo").linked.map { it.kind })
    }

    @Test
    fun aCardPeekKeepsEachTaskNameOnceAndSaysHowManyMoreThereAre() {
        val tracked =
            trackedOf(
                null,
                week(
                    "2026-01-05",
                    *Array(5) { task("Task ${it % 4}", "Atlas", if (it == 4) "Writing" else "Planning", 50 - it) },
                ),
            )

        val peek = partOf(tracked, PROJECT, "Atlas") { _, _ -> null }.peek()

        assertEquals(listOf("Task 0", "Task 1", "Task 2"), peek.tasks)
        assertEquals(1, peek.moreTasks)
    }
}
