package cf.construct.mobile.android

import android.graphics.Bitmap
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.platform.app.InstrumentationRegistry
import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.database.DatabaseConstruct
import cf.construct.mobile.core.database.SyncRecord
import cf.construct.mobile.core.model.DayMinutes
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.TimeTrackerPeriod
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask
import cf.construct.mobile.feature.timetracker.TimeTrackerActions
import cf.construct.mobile.feature.timetracker.TimeTrackerHolder
import cf.construct.mobile.feature.timetracker.TimeTrackerScreen
import cf.construct.mobile.feature.timetracker.TrackerExtras
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import org.junit.After
import org.junit.Rule
import java.io.File
import kotlin.test.Test
import kotlin.time.Instant

/**
 * The Time tracker page on the emulator, state by state, over a copy shaped like what the computer syncs: one day and
 * one week it sent, and days it did not. The real state holder runs behind the real screen, on the phone's clock set to
 * a fixed Tuesday. A run that passes `trackerTheme` also saves a picture of each state for the pull request.
 */
class TimeTrackerPageTest {
    @get:Rule
    val compose = createComposeRule()

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val theme = InstrumentationRegistry.getArguments().getString("trackerTheme")

    /** The periods the computer sent; anything else was never sent. */
    private class Copy(
        base: Construct,
    ) : Construct by base {
        val held = mutableMapOf<Pair<TrackerSpan, String>, TimeTrackerPeriod>()
        val changes = MutableSharedFlow<Unit>(replay = 1).also { it.tryEmit(Unit) }
        override val dashboardChanges: Flow<Unit> = changes

        override suspend fun getTimeTracker(
            span: TrackerSpan,
            start: String,
        ): Outcome<TimeTrackerPeriod> =
            held[span to start]?.let { Outcome.Ok(it) } ?: Outcome.Failed(DatabaseConstruct.NOT_SENT)
    }

    private fun task(
        name: String,
        project: String,
        activity: String,
        ticket: String,
        minutes: Int,
    ) = TrackerTask(name, "Atlas", activity, ticket, project, minutes, 1)

    private val dayTasks =
        listOf(
            task("Plan the release", "Atlas", "Planning", "ATL-1", 95),
            task("Review the pull request", "Atlas", "Review", "ATL-2", 40),
            task("Size the market", "Harbor", "Market research", "No ticket", 25),
        )

    private val weekTasks =
        dayTasks.map { it.copy(minutes = it.minutes * 3) } +
            task("Fix the login", "Harbor", "Development", "HBR-7", 210)

    private fun copy() =
        Copy(FakeConstruct(scope)).apply {
            held[TrackerSpan.DAY to "2026-12-01"] =
                TimeTrackerPeriod(
                    TrackerSpan.DAY,
                    "2026-12-01",
                    160,
                    5,
                    listOf(DayMinutes("2026-12-01", 160)),
                    dayTasks,
                )
            held[TrackerSpan.WEEK to "2026-11-30"] =
                TimeTrackerPeriod(
                    TrackerSpan.WEEK,
                    "2026-11-30",
                    weekTasks.sumOf { it.minutes },
                    14,
                    listOf(DayMinutes("2026-11-30", 300), DayMinutes("2026-12-01", 160), DayMinutes("2026-12-02", 140)),
                    weekTasks,
                )
        }

    private fun show(
        copy: Construct,
        record: SyncRecord = SyncRecord(dashboardToken = "t", zone = "UTC", syncedAt = "2026-12-01T10:30:00Z"),
        extras: TrackerExtras? = null,
    ) {
        lateinit var holder: TimeTrackerHolder
        compose.runOnUiThread {
            holder =
                TimeTrackerHolder(
                    copy,
                    { record },
                    scope,
                    { Instant.parse("2026-12-01T12:00:00Z") },
                    Dispatchers.Default,
                )
        }
        compose.setContent {
            ConstructTheme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    val state by holder.state.collectAsState()
                    TimeTrackerScreen(
                        state,
                        TimeTrackerActions(
                            onSpan = holder::showSpan,
                            onBy = holder::showBy,
                            onPrevious = holder::previous,
                            onNext = holder::next,
                            onToday = holder::showToday,
                            onPick = holder::pick,
                        ),
                        extras = extras,
                    )
                }
            }
        }
    }

    private fun shot(name: String) {
        if (theme == null) return
        compose.waitForIdle()
        val folder =
            File(
                checkNotNull(InstrumentationRegistry.getInstrumentation().targetContext.getExternalFilesDir(null)),
                "tracker-shots",
            ).apply { mkdirs() }
        val bitmap = capture().asAndroidBitmap()
        File(folder, "$theme-$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    /** A slow emulator can miss the capture's redraw deadline; the picture is taken again a few times. */
    private fun capture(): androidx.compose.ui.graphics.ImageBitmap {
        var last: Throwable? = null
        repeat(CAPTURE_TRIES) {
            try {
                return compose.onRoot().captureToImage()
            } catch (failure: androidx.compose.ui.test.ComposeTimeoutException) {
                last = failure
                Thread.sleep(CAPTURE_PAUSE_MS)
            }
        }
        throw checkNotNull(last)
    }

    private fun waitFor(tag: String) =
        compose.waitUntil(WAIT_MS) {
            compose.onAllNodesWithTag(tag).fetchSemanticsNodes().isNotEmpty()
        }

    @After
    fun stop() = scope.cancel()

    @Test
    fun thePlanTheTimePerAppAndATicketShowFromTheSampleData() {
        // A debug build has the sample data; a release build has none, and hides these parts.
        val extras = checkNotNull(trackerExtras())
        show(copy(), extras = extras)
        waitFor("tracker-total")
        shot("day-with-extras")
        compose.onNodeWithText("Websites").performScrollTo()
        shot("unread")
        compose.onNodeWithText("My tracker").performScrollTo()

        compose.onNodeWithText("Plan").performClick()
        compose.waitUntil(WAIT_MS) {
            compose.onAllNodesWithText("Goals for today").fetchSemanticsNodes().isNotEmpty()
        }
        shot("plan")
        compose.onNodeWithText("Delegate").performScrollTo()
        shot("plan-matrix")

        compose.onNodeWithText("My tracker").performScrollTo().performClick()
        compose.onNodeWithTag("tracker-ticket-0").performScrollTo().performClick()
        waitForText("Description")
        shot("ticket")
    }

    private fun waitForText(text: String) =
        compose.waitUntil(WAIT_MS) { compose.onAllNodesWithText(text).fetchSemanticsNodes().isNotEmpty() }

    @Test
    fun anEmptyCopyShowsTheEmptyState() {
        show(copy(), SyncRecord())
        waitFor("tracker-empty")
        compose.onNodeWithText("Nothing from your computer yet").assertExists()
        compose.onAllNodesWithTag("tracker-total").assertCountEquals(0)
        shot("empty")
    }

    @Test
    fun todayShowsTheComputersNumbersByProjectActivityAndTicketAndItsTasks() {
        show(copy())
        waitFor("tracker-total")
        compose.onNodeWithText("Updated", substring = true).assertExists()
        compose.onNodeWithTag("tracker-total").assertTextEquals("2 h 40 min")
        compose.onNodeWithTag("tracker-spent-project-Atlas").assertExists()
        compose.onNodeWithTag("tracker-spent-project-Harbor").assertExists()
        compose.onNodeWithTag("tracker-spent-project-Atlas").assertTextContains("2 h 15 min · 84%", substring = true)
        compose.onNodeWithTag("tracker-date").assertTextContains("Today · Tue, Dec 1")
        compose.onNodeWithText("in total today").assertExists()
        compose.onAllNodesWithTag("tracker-today").assertCountEquals(0)
        compose.onAllNodesWithTag("tracker-task-0").assertCountEquals(1)
        compose.onAllNodesWithTag("tracker-task-2").assertCountEquals(1)
        compose.onAllNodesWithTag("tracker-not-sent").assertCountEquals(0)
        compose.onNodeWithTag("tracker-next").assertIsNotEnabled()
        shot("day")

        compose.onNodeWithText("Activity types").performClick()
        compose.onNodeWithTag("tracker-spent-activity-Planning").assertExists()
        shot("day-activity")
        compose.onNodeWithText("Tickets").performClick()
        compose.onNodeWithTag("tracker-spent-ticket-ATL-1").assertExists()
        compose.onNodeWithTag("tracker-spent-ticket-No ticket").assertExists()
        shot("day-ticket")
    }

    @Test
    fun theWeekShowsTheMondayToSundayTotalAndMovesBackToAWeekTheComputerDidNotSend() {
        show(copy())
        waitFor("tracker-total")
        compose.onNodeWithText("Week").performClick()
        compose.onNodeWithText("This week · Nov 30 – Dec 6").assertExists()
        compose.onNodeWithTag("tracker-total").assertTextEquals("11 h 30 min")
        shot("week")

        compose.onNodeWithTag("tracker-previous").performClick()
        waitFor("tracker-not-sent")
        compose.onNodeWithText("Your computer has not sent the Time tracker for this week.").assertExists()
        compose.onNodeWithText("Last week · Nov 23 – Nov 29").assertExists()
        compose.onAllNodesWithTag("tracker-total").assertCountEquals(0)
        compose.onNodeWithTag("tracker-next").assertIsEnabled()
        shot("week-not-sent")
    }

    @Test
    fun aDayTheComputerDidNotSendSaysSoAndShowsNoZeros() {
        show(copy())
        waitFor("tracker-total")
        compose.onNodeWithTag("tracker-previous").performClick()
        waitFor("tracker-not-sent")
        compose.onNodeWithText("Your computer has not sent the Time tracker for this day.").assertExists()
        compose.onNodeWithText("Yesterday · Mon, Nov 30").assertExists()
        compose.onAllNodesWithTag("tracker-total").assertCountEquals(0)
        compose.onNodeWithText("Back to today").assertExists()
        compose.onNodeWithTag("tracker-today").performClick()
        waitFor("tracker-total")
        shot("day-not-sent")
    }

    @Test
    fun aDayTheComputerSentWithNoTimeSaysSoInWordsAndShowsNoBar() {
        val copy = copy()
        copy.held[TrackerSpan.DAY to "2026-11-30"] =
            TimeTrackerPeriod(TrackerSpan.DAY, "2026-11-30", 0, 0, listOf(DayMinutes("2026-11-30", 0)), emptyList())
        show(copy)
        waitFor("tracker-total")
        compose.onNodeWithTag("tracker-previous").performClick()
        compose.waitUntil(WAIT_MS) {
            compose.onAllNodesWithText("No time tracked yesterday").fetchSemanticsNodes().isNotEmpty()
        }
        compose.onAllNodesWithTag("tracker-total").assertCountEquals(0)
        compose.onAllNodesWithTag("tracker-not-sent").assertCountEquals(0)
        shot("day-no-time")
    }

    @Test
    fun aSyncThatBringsInADayShowsItWithoutTouchingThePage() {
        val copy = Copy(FakeConstruct(scope))
        show(copy)
        waitFor("tracker-not-sent")
        copy.held[TrackerSpan.DAY to "2026-12-01"] =
            TimeTrackerPeriod(
                TrackerSpan.DAY,
                "2026-12-01",
                25,
                1,
                listOf(DayMinutes("2026-12-01", 25)),
                dayTasks.takeLast(1),
            )
        copy.changes.tryEmit(Unit)
        waitFor("tracker-total")
        compose.onNodeWithTag("tracker-total").assertTextEquals("25 min")
    }

    private companion object {
        const val WAIT_MS = 10_000L
    }
}

private const val CAPTURE_TRIES = 8
private const val CAPTURE_PAUSE_MS = 1500L
