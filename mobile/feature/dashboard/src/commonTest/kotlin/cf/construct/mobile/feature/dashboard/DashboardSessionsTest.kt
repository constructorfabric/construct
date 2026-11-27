package cf.construct.mobile.feature.dashboard

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.database.DatabaseConstruct
import cf.construct.mobile.core.database.SyncRecord
import cf.construct.mobile.core.model.DashboardDocument
import cf.construct.mobile.core.model.DashboardInput
import cf.construct.mobile.core.model.DashboardNumbers
import cf.construct.mobile.core.model.DayBounds
import cf.construct.mobile.core.model.DocumentState
import cf.construct.mobile.core.model.GroupBy
import cf.construct.mobile.core.model.GroupMinutes
import cf.construct.mobile.core.model.GroupSession
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.Period
import cf.construct.mobile.core.model.Position
import cf.construct.mobile.core.model.Source
import cf.construct.mobile.core.model.Whose
import cf.construct.mobile.core.model.Widget
import cf.construct.mobile.core.model.WidgetKind
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.time.Instant

/** What the holder gives a row of a table: the sessions behind it, as the copy holds them. */
@OptIn(ExperimentalCoroutinesApi::class)
class DashboardSessionsTest {
    /** The copy as the holder sees it: the document, and the numbers under the days they were counted for. */
    private class Copy(
        base: Construct,
        val document: DashboardDocument,
    ) : Construct by base {
        val held = mutableMapOf<DashboardInput, DashboardNumbers>()
        override val dashboardChanges: Flow<Unit> = MutableSharedFlow<Unit>(replay = 1).also { it.tryEmit(Unit) }

        override suspend fun getDashboardDocument(): Outcome<DocumentState> = Outcome.Ok(DocumentState(document, null))

        override suspend fun getDashboardNumbers(input: DashboardInput): Outcome<DashboardNumbers> =
            held[input]?.let { Outcome.Ok(it) } ?: Outcome.Failed(DatabaseConstruct.NO_NUMBERS)
    }

    private val document =
        DashboardDocument(
            title = "My day",
            period = Period.TODAY,
            sessions = Whose.ALL,
            widgets =
                listOf(
                    Widget("table", WidgetKind.TABLE, Position(0, 0, 12, 3), groupBy = GroupBy.PROJECT),
                    Widget(
                        "screen",
                        WidgetKind.TABLE,
                        Position(0, 3, 12, 3),
                        groupBy = GroupBy.APP,
                        source = Source.ON_SCREEN,
                    ),
                ),
        )

    /** Berlin's day of a date in November 2026 (UTC+1): from the evening of the day before. */
    private fun berlin(day: Int) = DayBounds("2026-11-$day", "2026-11-${day - 1}T23:00:00Z", "2026-11-${day}T23:00:00Z")

    private fun session(
        start: String,
        end: String,
        minutes: Int,
    ) = GroupSession("2026-11-18T$start:00Z", "2026-11-18T$end:00Z", minutes, "claude", "shop", "No ticket", "abcd1234")

    private fun numbers(sessions: Map<String, List<GroupSession>>?) =
        DashboardNumbers(
            totalMinutes = 95,
            sessionCount = 3,
            days = emptyList(),
            groups = listOf(GroupMinutes("app", 60, 0.6, 2), GroupMinutes("web", 35, 0.4, 1)),
            sessionsByGroup = sessions,
        )

    private fun TestScope.holderOn(copy: Copy) =
        DashboardHolder(
            copy,
            { SyncRecord(zone = "Europe/Berlin", syncedAt = "2026-11-18T12:00:00Z") },
            backgroundScope,
            { Instant.parse("2026-11-18T12:00:00Z") },
            UnconfinedTestDispatcher(testScheduler),
        )

    private fun TestScope.copyWith(
        today: Map<String, List<GroupSession>>?,
        yesterday: Map<String, List<GroupSession>>? = null,
    ) = Copy(FakeConstruct(backgroundScope), document).also {
        it.held[DashboardInput.ForWidget(listOf(berlin(18)), "table")] = numbers(today)
        it.held[DashboardInput.ForWidget(listOf(berlin(17)), "table")] = numbers(yesterday)
    }

    private fun DashboardHolder.row(
        id: String,
        key: String,
    ): Pair<WidgetState, GroupMinutes> {
        val shown = state.value.widgets.first { it.widget.id == id }
        return shown to shown.numbers!!.groups.first { it.key == key }
    }

    @Test
    fun aRowGivesItsSessionsInTheComputersZoneAndTheyAddUpToTheRow() =
        runTest {
            val two = listOf(session("08:00", "08:40", 40), session("09:00", "09:20", 20))
            val holder = holderOn(copyWith(today = mapOf("app" to two, "web" to listOf(session("10:00", "10:35", 35)))))
            runCurrent()

            val (shown, row) = holder.row("table", "app")
            val sessions = holder.sessionsOf(shown, row)

            assertTrue(sessions.sent)
            assertEquals(listOf("09:00", "10:00"), sessions.lines.map { it.start })
            assertEquals(listOf("09:40", "10:20"), sessions.lines.map { it.end })
            assertEquals(row.minutes, sessions.lines.sumOf { it.minutes })
            assertFalse(sessions.sharedMinutes)
        }

    @Test
    fun sessionsThatOverlapAreSaidToShareTheirMinutesAndARowOfADayWithNoSessionsSaysThemNotSent() =
        runTest {
            val overlapping = listOf(session("08:00", "08:30", 30), session("08:20", "08:50", 30))
            val holder = holderOn(copyWith(today = mapOf("app" to overlapping)))
            runCurrent()
            val (today, app) = holder.row("table", "app")
            assertTrue(holder.sessionsOf(today, app).sharedMinutes)

            holder.previous()
            runCurrent()
            val (yesterday, yesterdayApp) = holder.row("table", "app")
            val none = holder.sessionsOf(yesterday, yesterdayApp)

            assertFalse(none.sent)
            assertEquals(emptyList(), none.lines)
        }

    @Test
    fun aRowTheComputerNamedNoSessionForInADayItSentSessionsForHasNoneAndIsNotSaidToBeNotSent() =
        runTest {
            val holder = holderOn(copyWith(today = mapOf("app" to listOf(session("08:00", "09:00", 60)))))
            runCurrent()

            val (shown, web) = holder.row("table", "web")
            val sessions = holder.sessionsOf(shown, web)

            assertTrue(sessions.sent)
            assertEquals(emptyList(), sessions.lines)
        }

    @Test
    fun aTableOfTheTimeOnScreenOpensNoSessionsAndOneOfAiSessionsDoes() =
        runTest {
            val copy = copyWith(today = null)
            copy.held[DashboardInput.ForWidget(listOf(berlin(18)), "screen")] = numbers(null)
            val holder = holderOn(copy)
            holder.showSource(Source.ON_SCREEN)
            runCurrent()
            val onScreen =
                holder.state.value.widgets
                    .associate { it.widget.id to it.rowsOpenSessions }
            holder.showSource(Source.AI_SESSIONS)
            runCurrent()
            val ai =
                holder.state.value.widgets
                    .associate { it.widget.id to it.rowsOpenSessions }

            assertEquals(mapOf("screen" to false), onScreen)
            assertEquals(mapOf("table" to true), ai)
        }
}
