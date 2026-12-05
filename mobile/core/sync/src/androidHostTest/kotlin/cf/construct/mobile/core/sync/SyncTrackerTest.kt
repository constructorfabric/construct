package cf.construct.mobile.core.sync

import app.cash.sqldelight.driver.jdbc.sqlite.JdbcSqliteDriver
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.sql.ConstructDatabase
import cf.construct.mobile.core.model.TrackerSpan
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The Time tracker the computer sends with the dashboard, as the copy on the phone keeps and reads it. */
class SyncTrackerTest {
    private val driver = JdbcSqliteDriver(JdbcSqliteDriver.IN_MEMORY).also { ConstructDatabase.Schema.create(it) }
    private val copy = CopyStore(driver)
    private val computer = FakeComputer()
    private val engine = SyncEngine(computer, copy, now = { "2026-11-10T12:00:00Z" })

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
