package cf.construct.mobile.feature.timetracker

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.database.DatabaseConstruct
import cf.construct.mobile.core.database.SyncRecord
import cf.construct.mobile.core.model.ActivityTotal
import cf.construct.mobile.core.model.DayMinutes
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.SessionGroup
import cf.construct.mobile.core.model.SessionSpan
import cf.construct.mobile.core.model.TimeTrackerPeriod
import cf.construct.mobile.core.model.TrackerActivity
import cf.construct.mobile.core.model.TrackerSession
import cf.construct.mobile.core.model.TrackerSessions
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask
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

@OptIn(ExperimentalCoroutinesApi::class)
class TimeTrackerHolderTest {
    /** The copy as the holder sees it: the periods the computer sent, each under its span and first day. */
    private class Copy(
        base: Construct,
    ) : Construct by base {
        val held = mutableMapOf<Pair<TrackerSpan, String>, TimeTrackerPeriod>()
        val asked = mutableListOf<Pair<TrackerSpan, String>>()
        var failure: String? = null
        private val changes = MutableSharedFlow<Unit>(replay = 1).also { it.tryEmit(Unit) }

        override val dashboardChanges: Flow<Unit> = changes

        fun changed() = changes.tryEmit(Unit)

        override suspend fun getTimeTracker(
            span: TrackerSpan,
            start: String,
        ): Outcome<TimeTrackerPeriod> {
            asked += span to start
            return failure?.let { Outcome.Failed(it) }
                ?: held[span to start]?.let { Outcome.Ok(it) }
                ?: Outcome.Failed(DatabaseConstruct.NOT_SENT)
        }
    }

    private fun TestScope.copy() = Copy(FakeConstruct(backgroundScope))

    private fun TestScope.holder(
        copy: Construct,
        record: () -> SyncRecord = { SyncRecord(dashboardToken = "t", zone = "Europe/Berlin", syncedAt = SYNCED_AT) },
    ) = TimeTrackerHolder(copy, record, backgroundScope, { WEDNESDAY_NOON }, UnconfinedTestDispatcher(testScheduler))

    private fun task(
        name: String,
        project: String,
        activity: String,
        ticket: String,
        minutes: Int,
    ) = TrackerTask(name, "Atlas", activity, ticket, project, minutes, 1)

    private val tasks =
        listOf(
            task("Plan the release", "atlas", "Planning", "ATL-1", 60),
            task("Size the market", "atlas", "Market research", "No ticket", 30),
            task("Fix the login", "bravo", "Planning", "BRV-7", 30),
        )

    /** The sessions behind the day: two of atlas, and one of them behind its first task. */
    private val behind =
        TrackerSessions(
            base = 29_388_000,
            sessions =
                listOf(
                    TrackerSession("claude-code", "aaaa1111", "atlas", "ATL-1"),
                    TrackerSession("codex", "bbbb2222", "atlas", "No ticket"),
                ),
            groups =
                mapOf(
                    "project" to
                        listOf(
                            SessionGroup(
                                "atlas",
                                listOf(SessionSpan(1, 600, 629, 30), SessionSpan(0, 540, 599, 60)),
                            ),
                        ),
                    "ticket" to listOf(SessionGroup("ATL-1", listOf(SessionSpan(0, 540, 599, 60)))),
                    "task" to
                        listOf(
                            SessionGroup(
                                listOf(
                                    "Plan the release",
                                    "Atlas",
                                    "Planning",
                                    "ATL-1",
                                    "atlas",
                                ).joinToString("\u001f"),
                                listOf(SessionSpan(0, 540, 599, 60)),
                            ),
                            SessionGroup(
                                listOf("Folded task", "Atlas", "Planning", "ATL-1", "atlas").joinToString("\u001f"),
                                listOf(SessionSpan(1, 600, 619, 20)),
                            ),
                        ),
                ),
        )

    private fun period(
        span: TrackerSpan,
        start: String,
    ) = TimeTrackerPeriod(span, start, 120, 4, listOf(DayMinutes(start, 120)), tasks)

    @Test
    fun showsTodayWithTheTimeSpentByProjectAndTheTasks() =
        runTest {
            val copy = copy()
            copy.held[TrackerSpan.DAY to "2026-11-18"] = period(TrackerSpan.DAY, "2026-11-18")
            val holder = holder(copy)
            runCurrent()

            val state = holder.state.value
            assertFalse(state.loading)
            assertTrue(state.hasCopy)
            assertTrue(state.sent)
            assertEquals(TrackerDay(2026, 11, 18), state.day)
            assertEquals(SYNCED_AT, state.updatedAt)
            assertEquals(120, state.totalMinutes)
            assertEquals(listOf("atlas" to 90, "bravo" to 30), state.spent.map { it.name to it.minutes })
            assertEquals(listOf(75, 25), state.spent.map { it.percent })
            assertEquals(listOf(2, 1), state.spent.map { it.tasks })
            assertEquals(listOf(60, 30, 30), state.tasks.map { it.minutes })
            assertFalse(state.notSent)
            assertFalse(state.isEmpty)
        }

    @Test
    fun groupsTheTasksByTheActivitiesOfTheCommonListWithOnlyThoseWithTime() =
        runTest {
            val copy = copy()
            val catalog =
                listOf(
                    TrackerActivity("Market research", "Identify the opportunity"),
                    TrackerActivity("Trend identification", "Identify the opportunity"),
                    TrackerActivity("Customer interviews", "Understand the problem"),
                    TrackerActivity("Planning", "Outside PM work"),
                )
            val unclear = tasks.map { if (it.name == "Size the market") it.copy(unclear = true) else it }
            copy.held[TrackerSpan.DAY to "2026-11-18"] =
                TimeTrackerPeriod(
                    TrackerSpan.DAY,
                    "2026-11-18",
                    120,
                    4,
                    listOf(DayMinutes("2026-11-18", 120)),
                    unclear,
                    catalog,
                )
            val holder = holder(copy)
            runCurrent()

            val groups = holder.state.value.activities
            assertEquals(listOf("Identify the opportunity", "Outside PM work"), groups.map { it.name })
            val research = groups.first().rows.single()
            assertEquals("Market research", research.name)
            assertEquals(30, research.minutes)
            assertEquals(1, research.occurrences)
            assertEquals(listOf("Size the market"), research.work)
            assertTrue(research.review)
            val planning = groups.last().rows.single()
            assertEquals(90, planning.minutes)
            assertEquals(2, planning.occurrences)
            assertEquals(listOf("Plan the release", "Fix the login"), planning.work)
            assertFalse(planning.review)
        }

    @Test
    fun showsNoActivitiesWhenTheComputerSentNoList() =
        runTest {
            val copy = copy()
            copy.held[TrackerSpan.DAY to "2026-11-18"] = period(TrackerSpan.DAY, "2026-11-18")
            val holder = holder(copy)
            runCurrent()

            assertTrue(
                holder.state.value.activities
                    .isEmpty(),
            )
        }

    @Test
    fun addsTheTasksUpByActivityTypeAndByTicketWithNoTicketLast() =
        runTest {
            val copy = copy()
            copy.held[TrackerSpan.DAY to "2026-11-18"] = period(TrackerSpan.DAY, "2026-11-18")
            val holder = holder(copy)
            runCurrent()

            holder.showBy(SpentBy.ACTIVITY)
            runCurrent()
            assertEquals(
                listOf("Planning" to 90, "Market research" to 30),
                holder.state.value.spent
                    .map { it.name to it.minutes },
            )

            holder.showBy(SpentBy.TICKET)
            runCurrent()
            assertEquals(
                listOf("ATL-1", "BRV-7", "No ticket"),
                holder.state.value.spent
                    .map { it.name },
            )
        }

    @Test
    fun aTicketRowNamesItsProjectOnlyWhenAllItsTasksShareIt() =
        runTest {
            val copy = copy()
            val more = tasks + task("Call the client", "bravo", "Planning", "", 30)
            copy.held[TrackerSpan.DAY to "2026-11-18"] =
                TimeTrackerPeriod(TrackerSpan.DAY, "2026-11-18", 150, 5, listOf(DayMinutes("2026-11-18", 150)), more)
            val holder = holder(copy)
            runCurrent()

            holder.showBy(SpentBy.TICKET)
            runCurrent()
            assertEquals(
                listOf("ATL-1" to "atlas", "BRV-7" to "bravo", "No ticket" to ""),
                holder.state.value.spent
                    .map { it.name to it.project },
            )
        }

    @Test
    fun theActivitiesTakeTheirTimeFromTheTotalsWhenTheItemFoldedTasks() =
        runTest {
            val copy = copy()
            val folded = tasks.take(2) + task("Other tasks", "bravo", "Other", "", 30)
            val totals =
                listOf(
                    ActivityTotal("Planning", 90, 2, 2),
                    ActivityTotal("Market research", 30, 1, 1),
                )
            copy.held[TrackerSpan.DAY to "2026-11-18"] =
                TimeTrackerPeriod(
                    TrackerSpan.DAY,
                    "2026-11-18",
                    120,
                    4,
                    listOf(DayMinutes("2026-11-18", 120)),
                    folded,
                    listOf(TrackerActivity("Market research", "Identify"), TrackerActivity("Planning", "Plan")),
                    totals,
                )
            val holder = holder(copy)
            runCurrent()

            holder.showBy(SpentBy.ACTIVITY)
            runCurrent()
            val state = holder.state.value
            assertEquals(listOf("Planning" to 90, "Market research" to 30), state.spent.map { it.name to it.minutes })
            assertEquals(listOf(75, 25), state.spent.map { it.percent })
            assertEquals(listOf(2, 1), state.spent.map { it.tasks })
            assertEquals(
                listOf("Market research" to 30, "Planning" to 90),
                state.activities.flatMap { group -> group.rows.map { it.name to it.minutes } },
            )
        }

    @Test
    fun theActivitiesAddUpTheirTasksWhenTheListIsWhole() =
        runTest {
            val copy = copy()
            copy.held[TrackerSpan.DAY to "2026-11-18"] =
                TimeTrackerPeriod(
                    TrackerSpan.DAY,
                    "2026-11-18",
                    120,
                    3,
                    listOf(DayMinutes("2026-11-18", 120)),
                    tasks,
                    listOf(TrackerActivity("Market research", "Identify"), TrackerActivity("Planning", "Plan")),
                    listOf(ActivityTotal("Planning", 91, 2, 3), ActivityTotal("Market research", 29, 1, 1)),
                )
            val holder = holder(copy)
            runCurrent()

            holder.showBy(SpentBy.ACTIVITY)
            runCurrent()
            val state = holder.state.value
            assertEquals(listOf("Planning" to 90, "Market research" to 30), state.spent.map { it.name to it.minutes })
            assertEquals(listOf(2, 1), state.spent.map { it.tasks })
            assertEquals(
                listOf("Market research" to 30, "Planning" to 90),
                state.activities.flatMap { group -> group.rows.map { it.name to it.minutes } },
            )
        }

    @Test
    fun aRowOrATaskOpensItsSessionsTheEarliestFirstAndSaysWhenNoneWereSent() =
        runTest {
            val copy = copy()
            val linked =
                tasks.map {
                    if (it.ticket ==
                        "ATL-1"
                    ) {
                        it.copy(ticketUrl = "https://track.example/issue/ATL-1")
                    } else {
                        it
                    }
                }
            copy.held[TrackerSpan.DAY to "2026-11-18"] =
                period(TrackerSpan.DAY, "2026-11-18").copy(tasks = linked, sessions = behind)
            val holder = holder(copy)
            runCurrent()

            holder.openRow("atlas")
            val opened = holder.state.value.sessions
            assertEquals("atlas", opened?.title)
            assertEquals(true, opened?.sent)
            assertEquals(listOf("aaaa1111", "bbbb2222"), opened?.lines?.map { it.session })
            assertEquals(listOf(60, 30), opened?.lines?.map { it.minutes })
            assertEquals("claude-code", opened?.lines?.first()?.tool)
            holder.openTask(tasks.first())
            assertEquals(
                listOf("aaaa1111"),
                holder.state.value.sessions
                    ?.lines
                    ?.map { it.session },
            )
            holder.openRow("bravo")
            assertEquals(
                false,
                holder.state.value.sessions
                    ?.sent,
            )
            // The folded row opens the sessions of the tasks of its project and ticket that are not listed.
            holder.openTask(TrackerTask("Other tasks", "", "Other", "ATL-1", "atlas", 20, 1))
            assertEquals(
                listOf("bbbb2222"),
                holder.state.value.sessions
                    ?.lines
                    ?.map { it.session },
            )
            holder.closeSessions()
            assertEquals(null, holder.state.value.sessions)
        }

    @Test
    fun aTicketsRowOpensItsSessionsWithTheLinkOfTheTicket() =
        runTest {
            val copy = copy()
            val linked =
                tasks.map {
                    if (it.ticket ==
                        "ATL-1"
                    ) {
                        it.copy(ticketUrl = "https://track.example/issue/ATL-1")
                    } else {
                        it
                    }
                }
            copy.held[TrackerSpan.DAY to "2026-11-18"] =
                period(TrackerSpan.DAY, "2026-11-18").copy(tasks = linked, sessions = behind)
            val holder = holder(copy)
            runCurrent()

            holder.showBy(SpentBy.TICKET)
            runCurrent()
            // The ticket's row carries its link, which the screen opens in place of the sessions.
            assertEquals(
                listOf("https://track.example/issue/ATL-1", "", ""),
                holder.state.value.spent
                    .map { it.ticketUrl },
            )
            holder.openRow("ATL-1")
            assertEquals(
                "https://track.example/issue/ATL-1",
                holder.state.value.sessions
                    ?.ticketUrl,
            )
            assertEquals(
                "https://track.example/issue/ATL-1",
                holder.state.value.sessions
                    ?.lines
                    ?.firstOrNull()
                    ?.ticketUrl,
            )
        }

    @Test
    fun asksForTheWeekByItsMondayAndMovesByDaysAndWeeksUpToToday() =
        runTest {
            val copy = copy()
            val holder = holder(copy)
            runCurrent()
            holder.showSpan(TrackerSpan.WEEK)
            runCurrent()
            assertEquals(TrackerSpan.WEEK to "2026-11-16", copy.asked.last())
            assertEquals(TrackerDay(2026, 11, 16), holder.state.value.first)
            assertEquals(TrackerDay(2026, 11, 22), holder.state.value.last)
            assertFalse(holder.state.value.canGoNext)

            holder.previous()
            runCurrent()
            assertEquals(TrackerSpan.WEEK to "2026-11-09", copy.asked.last())
            assertTrue(holder.state.value.canGoNext)
            assertFalse(holder.state.value.onToday)

            holder.next()
            holder.next()
            runCurrent()
            assertEquals(TrackerSpan.WEEK to "2026-11-16", copy.asked.last())

            holder.showSpan(TrackerSpan.DAY)
            holder.previous()
            runCurrent()
            assertEquals(TrackerSpan.DAY to "2026-11-17", copy.asked.last())
            holder.showToday()
            runCurrent()
            assertTrue(holder.state.value.onToday)
        }

    @Test
    fun tellsHowFarBackThePeriodIsSoThePageCanSayTodayYesterdayAndLastWeek() =
        runTest {
            val holder = holder(copy())
            runCurrent()
            assertEquals(PeriodAge.CURRENT, holder.state.value.age)
            holder.previous()
            runCurrent()
            assertEquals(PeriodAge.PREVIOUS, holder.state.value.age)
            holder.previous()
            runCurrent()
            assertEquals(PeriodAge.EARLIER, holder.state.value.age)

            holder.showSpan(TrackerSpan.WEEK)
            runCurrent()
            assertEquals(PeriodAge.CURRENT, holder.state.value.age)
            holder.previous()
            runCurrent()
            assertEquals(PeriodAge.PREVIOUS, holder.state.value.age)
            holder.previous()
            runCurrent()
            assertEquals(PeriodAge.EARLIER, holder.state.value.age)
        }

    @Test
    fun aPeriodTheComputerDidNotSendIsNotSentAndNotZero() =
        runTest {
            val copy = copy()
            val holder = holder(copy)
            runCurrent()

            val state = holder.state.value
            assertTrue(state.notSent)
            assertFalse(state.sent)
            assertEquals(null, state.failure)
            assertEquals(0, state.tasks.size)
            assertTrue(state.hasCopy)
        }

    @Test
    fun aCopyWithNothingFromAComputerIsEmpty() =
        runTest {
            val copy = copy()
            val holder = holder(copy, record = { SyncRecord() })
            runCurrent()

            assertTrue(holder.state.value.isEmpty)
            assertFalse(holder.state.value.notSent)
            assertTrue(copy.asked.isEmpty())
        }

    @Test
    fun aSyncThatChangesTheCopyShowsByItself() =
        runTest {
            val copy = copy()
            val holder = holder(copy)
            runCurrent()
            assertTrue(holder.state.value.notSent)

            copy.held[TrackerSpan.DAY to "2026-11-18"] = period(TrackerSpan.DAY, "2026-11-18")
            copy.changed()
            runCurrent()

            assertTrue(holder.state.value.sent)
        }

    @Test
    fun aFailedReadShowsItsReasonAndKeepsWhatWasOnScreen() =
        runTest {
            val copy = copy()
            copy.held[TrackerSpan.DAY to "2026-11-18"] = period(TrackerSpan.DAY, "2026-11-18")
            val holder = holder(copy)
            runCurrent()

            copy.failure = "the copy is damaged"
            copy.changed()
            runCurrent()

            assertEquals("the copy is damaged", holder.state.value.failure)
            assertEquals(120, holder.state.value.totalMinutes)
        }

    @Test
    fun anUnreadableRecordIsAFailureNotAnEmptyPage() =
        runTest {
            val holder = holder(copy(), record = { error("a damaged file") })
            runCurrent()

            assertEquals("the copy could not be read", holder.state.value.failure)
            assertFalse(holder.state.value.isEmpty)
        }

    @Test
    fun pickingADateAfterTodayStaysOnToday() =
        runTest {
            val copy = copy()
            val holder = holder(copy)
            runCurrent()

            holder.pick(TrackerDay(2026, 12, 30))
            runCurrent()
            assertEquals(TrackerDay(2026, 11, 18), holder.state.value.day)
            holder.pick(TrackerDay(2026, 2, 31))
            runCurrent()
            assertEquals(TrackerDay(2026, 11, 18), holder.state.value.day)
            holder.pick(TrackerDay(2026, 11, 3))
            runCurrent()
            assertEquals(TimeTrackerSpanDay, copy.asked.last().first)
            assertEquals("2026-11-03", copy.asked.last().second)
        }

    private companion object {
        val TimeTrackerSpanDay = TrackerSpan.DAY
        const val SYNCED_AT = "2026-11-18T10:30:00Z"
        val WEDNESDAY_NOON = Instant.parse("2026-11-18T11:00:00Z")
    }
}
