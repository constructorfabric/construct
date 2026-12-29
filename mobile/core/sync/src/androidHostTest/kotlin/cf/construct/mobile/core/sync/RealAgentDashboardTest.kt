package cf.construct.mobile.core.sync

import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.model.DashboardInput
import cf.construct.mobile.core.model.DayBounds
import cf.construct.mobile.core.model.TrackerSpan
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import org.junit.Test
import java.time.LocalDate
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

private val OLDER_COMMANDS = setOf("sync-dashboard", "sync-document")

/** The dashboard and the Time tracker of the computer, with the agent's own test program (see [RealAgentTest]). */
class RealAgentDashboardTest : RealAgentTest() {
    /** Two projects on one day, and one of them on the next. */
    private fun worked(name: String) =
        data(name).apply {
            sessions =
                listOf(
                    MadeUpData.session("app", "2026-11-02T10:00:00Z", "2026-11-02T10:01:00Z", "2026-11-02T10:02:00Z"),
                    MadeUpData.session("site", "2026-11-02T12:00:00Z", "2026-11-03T09:00:00Z"),
                )
            document =
                Json
                    .parseToJsonElement(
                        """
                        {"type": "gts.cf.construct.dashboard.dashboard.v1~cf.construct.dashboard.activity.v1~",
                         "title": "Activity",
                         "payload": {"period": "this_week", "sessions": "own", "hidden_projects": [],
                          "project_names": {}, "widgets": [{"id": "total", "kind": "total",
                          "position": {"column": 0, "row": 0, "width": 12, "height": 2}}]}}
                        """,
                    ).jsonObject
            write()
        }

    private fun total(day: String) =
        copy.numbers(
            DashboardInput.ForWidget(listOf(DayBounds(day, "${day}T00:00:00Z", next(day))), "total"),
        )

    /** The first moment of the day after, which is where a day ends. */
    private fun next(day: String) = LocalDate.parse(day).plusDays(1).toString() + "T00:00:00Z"

    private fun CopyStore.held() =
        listOf(
            document().document,
            syncRecord().zone,
            timeTracker(TrackerSpan.DAY, "2026-11-02"),
            timeTracker(TrackerSpan.DAY, "2026-11-03"),
            timeTracker(TrackerSpan.WEEK, "2026-11-02"),
            total("2026-11-02"),
            total("2026-11-03"),
        ).map { assertNotNull(it) }

    @Test
    fun theDashboardIsTheSameByItsTypesAndByTheCommandsOfAnOlderComputer() {
        pair(start("a", worked("a")))
        engine = SyncEngine(older(counting(phone)), copy)
        assertEquals(SyncResult.Done, sync())
        assertTrue(asked.containsAll(OLDER_COMMANDS) && asked.none { it in DASHBOARD_TYPES }, "$asked")
        val byTheCommands = copy.held()

        // The computer is updated: the token is the same, so nothing is counted again.
        engine = SyncEngine(counting(phone), copy)
        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertTrue(asked.none { it in DASHBOARD_TYPES + OLDER_COMMANDS }, "$asked")

        copy.adoptComputer("another")
        assertNull(copy.timeTracker(TrackerSpan.DAY, "2026-11-02"))
        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(DASHBOARD_TYPES, asked.filter { it in DASHBOARD_TYPES }.toSet())
        assertTrue(asked.none { it in OLDER_COMMANDS }, "$asked")

        assertEquals(byTheCommands, copy.held())
        val day = assertNotNull(copy.timeTracker(TrackerSpan.DAY, "2026-11-02"))
        assertEquals(setOf("app", "site"), day.tasks.map { it.project }.toSet())
        assertEquals(2, assertNotNull(day.sessions).sessions.size)
        assertEquals(
            listOf("total"),
            copy
                .document()
                .document
                ?.widgets
                ?.map { it.id },
        )
    }
}
