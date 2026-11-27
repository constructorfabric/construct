package cf.construct.mobile.core.sync

import app.cash.sqldelight.driver.jdbc.sqlite.JdbcSqliteDriver
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.sql.ConstructDatabase
import cf.construct.mobile.core.model.DashboardInput
import cf.construct.mobile.core.model.DayBounds
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull

private const val T8 = "2026-11-01T08:00:00Z"
private const val T9 = "2026-11-01T08:40:00Z"

/** What the sync does with the sessions behind the groups of the numbers. */
class SyncSessionsTest {
    private val driver = JdbcSqliteDriver(JdbcSqliteDriver.IN_MEMORY).also { ConstructDatabase.Schema.create(it) }
    private val copy = CopyStore(driver)
    private val computer = FakeComputer()
    private val engine = SyncEngine(computer, copy, now = { "2026-11-10T12:00:00Z" })

    private fun serveSomething() {
        computer.numbers =
            listOf(
                numbersItem("total", "2026-11-01", 60),
                numbersItem("total", "2026-11-02", 90),
            )
    }

    private fun input(
        widget: String,
        day: String,
    ) = DashboardInput.ForWidget(listOf(DayBounds(day, "${day}T00:00:00Z", "${day}T23:59:00Z")), widget)

    @Test
    fun theSessionsBehindAGroupComeWithTheNumbersOfTheirDayAndAGroupInSeveralItemsIsPutTogether() =
        runTest {
            serveSomething()
            computer.sessions =
                listOf(
                    sessionsItem(
                        "total",
                        "2026-11-01",
                        "shop",
                        listOf(Triple(T8, T9, 40)),
                    ),
                    sessionsItem(
                        "total",
                        "2026-11-01",
                        "shop",
                        listOf(Triple("2026-11-01T09:00:00Z", "2026-11-01T09:20:00Z", 20)),
                    ),
                )

            assertEquals(SyncResult.Done, engine.sync { })

            val sent = copy.numbers(input("total", "2026-11-01"))?.sessionsByGroup
            assertEquals(listOf(40, 20), sent?.get("shop")?.map { it.minutes })
            assertEquals("claude", sent?.get("shop")?.first()?.tool)
            // The numbers of a day the computer sent no sessions for keep none: the page says so.
            assertNull(copy.numbers(input("total", "2026-11-02"))?.sessionsByGroup)
        }

    @Test
    fun sessionsThatCannotBeGivenNowLeaveTheDashboardAsItWasAndItIsReadAtALaterSync() =
        runTest {
            serveSomething()
            computer.sessions = listOf(sessionsItem("total", "2026-11-01", "shop", listOf(Triple(T8, T9, 40))))
            assertEquals(SyncResult.Done, engine.sync { })
            val kept = copy.syncRecord().dashboardToken
            computer.numbers += numbersItem("total", "2026-11-03", 10)
            computer.sessionsError = "dashboard unavailable"

            assertEquals(SyncResult.Done, engine.sync { })

            // Neither the new numbers nor a copy without sessions: what was kept stays.
            assertEquals(kept, copy.syncRecord().dashboardToken)
            assertNull(copy.numbers(input("total", "2026-11-03")))
            assertEquals(
                40,
                copy
                    .numbers(input("total", "2026-11-01"))
                    ?.sessionsByGroup
                    ?.get("shop")
                    ?.first()
                    ?.minutes,
            )

            computer.sessionsError = null
            assertEquals(SyncResult.Done, engine.sync { })
            assertNotNull(copy.numbers(input("total", "2026-11-03")))
        }

    @Test
    fun aDashboardThatChangesBetweenItsNumbersAndItsSessionsIsReadAgain() =
        runTest {
            serveSomething()
            computer.sessions = listOf(sessionsItem("total", "2026-11-01", "shop", listOf(Triple(T8, T9, 40))))
            var changed = false
            computer.beforeAnswer = { command ->
                if (command == "sync-dashboard-sessions" && !changed) {
                    changed = true
                    computer.numbers += numbersItem("total", "2026-11-03", 10)
                }
            }

            assertEquals(SyncResult.Done, engine.sync { })

            assertNotNull(copy.numbers(input("total", "2026-11-03")))
            assertEquals(
                40,
                copy
                    .numbers(input("total", "2026-11-01"))
                    ?.sessionsByGroup
                    ?.get("shop")
                    ?.first()
                    ?.minutes,
            )
        }

    @Test
    fun aComputerThatDoesNotKnowTheSessionsStillGivesTheNumbers() =
        runTest {
            serveSomething()
            computer.knowsSessions = false

            assertEquals(SyncResult.Done, engine.sync { })

            assertEquals(60, copy.numbers(input("total", "2026-11-01"))?.totalMinutes)
            assertNull(copy.numbers(input("total", "2026-11-01"))?.sessionsByGroup)
        }
}
