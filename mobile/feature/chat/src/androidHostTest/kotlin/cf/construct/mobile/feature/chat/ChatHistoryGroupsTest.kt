package cf.construct.mobile.feature.chat

import cf.construct.mobile.core.model.ConversationSummary
import java.time.LocalDate
import java.time.ZoneId
import kotlin.test.Test
import kotlin.test.assertEquals

class ChatHistoryGroupsTest {
    private val today = LocalDate.of(2026, 12, 7)

    /** Noon of [day] where the test runs, so the chat is on that day whatever the zone. */
    private fun at(day: LocalDate) =
        day
            .atTime(12, 0)
            .atZone(ZoneId.systemDefault())
            .toInstant()
            .toString()

    private fun chat(
        id: String,
        daysAgo: Long,
    ) = ConversationSummary(id, id, at(today.minusDays(daysAgo)))

    @Test
    fun theDaysFallInTodayYesterdayTheWeekAndEarlier() {
        assertEquals(HistoryGroup.TODAY, historyGroup(at(today), today))
        assertEquals(HistoryGroup.YESTERDAY, historyGroup(at(today.minusDays(1)), today))
        assertEquals(HistoryGroup.PREVIOUS_WEEK, historyGroup(at(today.minusDays(2)), today))
        assertEquals(HistoryGroup.PREVIOUS_WEEK, historyGroup(at(today.minusDays(6)), today))
        assertEquals(HistoryGroup.EARLIER, historyGroup(at(today.minusDays(7)), today))
        assertEquals(HistoryGroup.EARLIER, historyGroup(at(today.minusDays(300)), today))
    }

    @Test
    fun aDayAheadOfTheClockCountsAsToday() {
        assertEquals(HistoryGroup.TODAY, historyGroup(at(today.plusDays(1)), today))
    }

    @Test
    fun aTimeThatCannotBeReadIsEarlierAndShownAsItIs() {
        assertEquals(HistoryGroup.EARLIER, historyGroup("sometime", today))
        assertEquals("sometime", chatDate("sometime", today))
    }

    @Test
    fun theGroupsKeepTheOrderTheChatsCameInAndLeaveOutAnEmptyOne() {
        val chats = listOf(chat("a", 0), chat("b", 0), chat("c", 3), chat("d", 40), chat("e", 41))

        val groups = historyGroups(chats, today)

        assertEquals(
            listOf(
                HistoryGroup.TODAY to listOf("a", "b"),
                HistoryGroup.PREVIOUS_WEEK to listOf("c"),
                HistoryGroup.EARLIER to listOf("d", "e"),
            ),
            groups.map { (group, summaries) -> group to summaries.map { it.id } },
        )
    }

    @Test
    fun noChatsMakeNoGroups() {
        assertEquals(emptyList(), historyGroups(emptyList(), today))
    }

    @Test
    fun aRowSaysTodayYesterdayTheWeekdayOrTheDate() {
        assertEquals("Today", chatDate(at(today), today))
        assertEquals("Yesterday", chatDate(at(today.minusDays(1)), today))
        // 7 December 2026 is a Monday, so two days back is the Saturday.
        assertEquals("Saturday", chatDate(at(today.minusDays(2)), today))
        assertEquals("29 Nov", chatDate(at(LocalDate.of(2026, 11, 29)), today))
        assertEquals("30 Dec 2025", chatDate(at(LocalDate.of(2025, 12, 30)), today))
    }
}
