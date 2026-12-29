package cf.construct.mobile.core.sync

import app.cash.sqldelight.driver.jdbc.sqlite.JdbcSqliteDriver
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.FORMAT_TYPES
import cf.construct.mobile.core.database.sql.ConstructDatabase
import cf.construct.mobile.core.model.TrackerSpan
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** With a computer that has the dashboard as types. */
class SyncTrackerTest : TimeTrackerTest(FORMAT_TYPES) {
    @Test
    fun aDashboardThatChangesBetweenItsNumbersAndItsTimeTrackerIsReadAgain() =
        runTest {
            computer.numbers = listOf(numbersItem("total", "2026-11-03", 30), oneDay("2026-11-03", 30.0))
            becomesAnotherAtTheSecondRequest()
            assertEquals(SyncResult.Done, engine.sync())
            assertThatTheNewDashboardIsHeld()
        }
}

/** With a computer that has only the older commands. */
class SyncTrackerOlderTest : TimeTrackerTest(format = 3)

/** With a computer that has types, and its dashboard by the older commands only. */
class SyncTrackerOlderDashboardTest : TimeTrackerTest(FORMAT_TYPES, dashboardAsTypes = false)

/** The Time tracker the computer sends with the dashboard, as the copy on the phone keeps and reads it. */
abstract class TimeTrackerTest(
    format: Int,
    dashboardAsTypes: Boolean = true,
) {
    private val driver = JdbcSqliteDriver(JdbcSqliteDriver.IN_MEMORY).also { ConstructDatabase.Schema.create(it) }
    protected val copy = CopyStore(driver)
    protected val computer =
        FakeComputer().also {
            it.format = format
            it.dashboardAsTypes = dashboardAsTypes
        }
    protected val engine = SyncEngine(computer, copy, now = { "2026-11-10T12:00:00Z" })

    @AfterTest
    fun everythingWasAskedTheWayTheComputerHasIt() = assertTrue(computer.wasAskedItsWay())

    protected fun oneDay(
        day: String,
        minutes: Double,
    ) = trackerItem("day", day, listOf(day to minutes), listOf(trackerTask("One", minutes)))

    protected fun becomesAnotherAtTheSecondRequest() {
        var asked = 0
        computer.beforeAnswer = {
            if ((it == "sync-dashboard" || it == "sync-document") && ++asked == 2) {
                computer.numbers = listOf(numbersItem("total", "2026-11-04", 45), oneDay("2026-11-04", 45.0))
                computer.zone = "Asia/Tokyo"
            }
        }
    }

    protected fun assertThatTheNewDashboardIsHeld() {
        assertNull(copy.timeTracker(TrackerSpan.DAY, "2026-11-03"))
        assertEquals(45, copy.timeTracker(TrackerSpan.DAY, "2026-11-04")?.totalMinutes)
        assertEquals("Asia/Tokyo", copy.syncRecord().zone)
    }

    @Test
    fun aDashboardThatChangesWhileItIsReadIsReadAgainAndIsNotAMixOfTwo() =
        runTest {
            computer.numbers =
                (1..5).map { numbersItem("total", "2026-11-0$it", 30) } + oneDay("2026-11-03", 30.0)
            becomesAnotherAtTheSecondRequest()
            assertEquals(SyncResult.Done, engine.sync())
            assertThatTheNewDashboardIsHeld()
        }

    @Test
    fun aDashboardWithNoPageKeepsItsZoneAndItsTimeTracker() =
        runTest {
            computer.document = null
            computer.zone = "Asia/Tokyo"
            computer.numbers = listOf(oneDay("2026-11-03", 30.0))
            assertEquals(SyncResult.Done, engine.sync())
            assertNull(copy.document().document)
            assertEquals("Asia/Tokyo", copy.syncRecord().zone)
            assertEquals(30, copy.timeTracker(TrackerSpan.DAY, "2026-11-03")?.totalMinutes)
        }

    @Test
    fun theSessionsAndTheWholeTasksOfAPeriodAreReadWithIt() =
        runTest {
            fun of(
                kind: String,
                vararg more: Pair<String, JsonElement>,
            ) = JsonObject(
                mapOf(
                    "kind" to JsonPrimitive(kind),
                    "period" to JsonPrimitive("day"),
                    "start" to JsonPrimitive("2026-11-03"),
                ) + more,
            )

            fun share(
                part: Int,
                task: JsonObject,
            ) = of(
                "tracker-tasks",
                "part" to JsonPrimitive(part),
                "parts" to JsonPrimitive(2),
                "tasks" to JsonArray(listOf(task)),
            )
            val session = JsonArray(listOf("s1", "Claude Code", "atlas", "Plan").map(::JsonPrimitive))
            computer.numbers =
                listOf(
                    share(1, trackerTask("Fix the sync", 30.0)),
                    trackerItem(
                        "day",
                        "2026-11-03",
                        listOf("2026-11-03" to 90.0),
                        listOf(trackerTask("Other tasks", 90.0)),
                    ),
                    of("tracker-sessions", "base" to JsonPrimitive(7L), "sessions" to JsonArray(listOf(session))),
                    share(0, trackerTask("Plan the release", 60.0)),
                )
            assertEquals(SyncResult.Done, engine.sync())
            val day = assertNotNull(copy.timeTracker(TrackerSpan.DAY, "2026-11-03"))
            assertEquals(listOf("Plan the release", "Fix the sync"), day.tasks.map { it.name })
            assertEquals(7L, day.sessions?.base)
            assertEquals(1, day.sessions?.sessions?.size)
        }

    @Test
    fun theDashboardStepCountsItsNumbersAndNotTheTimeTrackerBesideThem() =
        runTest {
            computer.numbers =
                listOf(
                    trackerItem("day", "2026-11-03", listOf("2026-11-03" to 30.0), listOf(trackerTask("One", 30.0))),
                    trackerItem("day", "2026-11-04", listOf("2026-11-04" to 15.0), listOf(trackerTask("Two", 15.0))),
                    numbersItem("total", "2026-11-03", 30),
                    numbersItem("total", "2026-11-04", 15),
                )
            val seen = mutableListOf<StepProgress>()
            assertEquals(SyncResult.Done, engine.sync { seen += it })
            val dashboard = seen.filter { it.step == SyncStep.DASHBOARD }
            assertEquals(StepProgress(SyncStep.DASHBOARD, 2, 2, done = true), dashboard.last())
            // The count rises to the same number and never past it, so it does not go down at the end.
            val counts = dashboard.map { it.copied }
            assertEquals(counts.sorted(), counts)
        }

    @Test
    fun theTimeTrackerOfADayAndOfAWeekIsReadFromTheCopy() =
        runTest {
            computer.numbers =
                listOf(
                    trackerItem(
                        "day",
                        "2026-11-03",
                        listOf("2026-11-03" to 90.0),
                        listOf(trackerTask("Plan the release", 60.0, "Planning"), trackerTask("Fix the sync", 30.4)),
                    ),
                    trackerItem(
                        "week",
                        "2026-11-02",
                        (2..8).map { "2026-11-0$it" to if (it == 3) 90.0 else 0.0 },
                        listOf(trackerTask("Plan the release", 60.0, "Planning"), trackerTask("Fix the sync", 30.0)),
                    ),
                    // A kind and a period this phone does not know are left out.
                    buildJsonObject {
                        put("kind", "tracker")
                        put("period", "fortnight")
                        put("start", "2026-11-02")
                    },
                    buildJsonObject { put("kind", "hologram") },
                    numbersItem("total", "2026-11-03", 90),
                )

            assertEquals(SyncResult.Done, engine.sync())

            val day = copy.timeTracker(TrackerSpan.DAY, "2026-11-03")
            assertNotNull(day)
            assertEquals(90, day.totalMinutes)
            assertEquals(listOf("Plan the release", "Fix the sync"), day.tasks.map { it.name })
            assertEquals(listOf(60, 30), day.tasks.map { it.minutes })
            assertEquals("Planning", day.tasks.first().activity)
            val week = copy.timeTracker(TrackerSpan.WEEK, "2026-11-02")
            assertNotNull(week)
            assertEquals(7, week.days.size)
            assertEquals(90, week.days.sumOf { it.minutes })
            assertEquals(2, week.tasks.size)
            // A day the computer did not send is not a day with no time.
            assertNull(copy.timeTracker(TrackerSpan.DAY, "2026-11-04"))
            assertNull(copy.timeTracker(TrackerSpan.WEEK, "2026-11-09"))
        }

    @Test
    fun theUnclearTasksAndTheCommonListOfActivitiesAreKept() =
        runTest {
            val unclear =
                JsonObject(trackerTask("Size the market", 30.0, "Market research") + ("unclear" to JsonPrimitive(true)))
            val item =
                trackerItem(
                    "day",
                    "2026-11-03",
                    listOf("2026-11-03" to 90.0),
                    listOf(trackerTask("Plan", 60.0), unclear),
                )
            val activities =
                JsonArray(
                    listOf(
                        buildJsonObject {
                            put("name", "Market research")
                            put("group", "Identify the opportunity")
                            put("frequency", "Once")
                        },
                        // An entry without a group is left out.
                        buildJsonObject { put("name", "Nameless") },
                    ),
                )
            val answer = item["answer"] as JsonObject
            computer.numbers =
                listOf(JsonObject(item + ("answer" to JsonObject(answer + ("activities" to activities)))))

            assertEquals(SyncResult.Done, engine.sync())

            val day = assertNotNull(copy.timeTracker(TrackerSpan.DAY, "2026-11-03"))
            assertEquals(listOf(false, true), day.tasks.map { it.unclear })
            assertEquals(
                listOf("Market research" to "Identify the opportunity"),
                day.activities.map {
                    it.name to
                        it.group
                },
            )
        }

    @Test
    fun aTaskWithoutTheUnclearMemberIsClear() =
        runTest {
            computer.numbers =
                listOf(trackerItem("day", "2026-11-03", listOf("2026-11-03" to 30.0), listOf(trackerTask("One", 30.0))))
            engine.sync()

            val day = assertNotNull(copy.timeTracker(TrackerSpan.DAY, "2026-11-03"))
            assertFalse(day.tasks.single().unclear)
            assertTrue(day.activities.isEmpty())
        }

    @Test
    fun theTimeTrackerIsReplacedByTheNextSyncAndGoesWithEverythingElse() =
        runTest {
            computer.numbers =
                listOf(trackerItem("day", "2026-11-03", listOf("2026-11-03" to 30.0), listOf(trackerTask("One", 30.0))))
            engine.sync()
            computer.numbers =
                listOf(trackerItem("day", "2026-11-04", listOf("2026-11-04" to 15.0), listOf(trackerTask("Two", 15.0))))
            engine.sync()

            assertNull(copy.timeTracker(TrackerSpan.DAY, "2026-11-03"))
            assertEquals(15, copy.timeTracker(TrackerSpan.DAY, "2026-11-04")?.totalMinutes)

            copy.deleteEverything()

            assertNull(copy.timeTracker(TrackerSpan.DAY, "2026-11-04"))
        }
}
