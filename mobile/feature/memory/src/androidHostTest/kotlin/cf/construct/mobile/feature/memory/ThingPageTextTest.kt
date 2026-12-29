package cf.construct.mobile.feature.memory

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class ThingPageTextTest {
    private fun item(
        due: String?,
        days: Int?,
        tone: DueTone?,
        done: Boolean = false,
    ) = PageCommitment("i", CommitmentKind.ACTION, "Send", due, tone, days, done)

    @Test
    fun marksSayOverdueTodayTomorrowSoonAndLater() {
        assertEquals("Overdue · was due 8 Jan", commitmentMark(item("2026-01-08", -2, DueTone.OVERDUE), 2026))
        assertEquals("Due today", commitmentMark(item("2026-01-10", 0, DueTone.SOON), 2026))
        assertEquals("Due tomorrow", commitmentMark(item("2026-01-11", 1, DueTone.SOON), 2026))
        assertEquals("Due in 2 days · 12 Jan", commitmentMark(item("2026-01-12", 2, DueTone.SOON), 2026))
        assertEquals("Due 31 Jan", commitmentMark(item("2026-01-31", 21, DueTone.LATER), 2026))
        assertEquals("Due 3 Feb 2027", commitmentMark(item("2027-02-03", 400, DueTone.LATER), 2026))
    }

    @Test
    fun aDoneItemSaysWhenItWasDoneAndAnItemWithNoDayHasNoMark() {
        val done = item("2026-01-02", -8, null, done = true)
        assertEquals("Done", commitmentMark(done, 2026))
        assertEquals("Done 7 Jan", commitmentMark(done.copy(doneOn = "2026-01-07"), 2026))
        assertEquals("Done today", commitmentMark(done.copy(doneOn = "2026-01-10", doneToday = true), 2026))
        assertNull(commitmentMark(item(null, null, null), 2026))
    }

    @Test
    fun aPromiseSaysWhoMadeItToWhom() {
        val you = PageName("you", you = true)
        val omar = PageName("Omar Haddad", "omar")
        assertEquals("You → Omar Haddad", promiseText(PageDetails(from = you, to = omar)) {}?.text)
        assertEquals("Omar Haddad → you", promiseText(PageDetails(from = omar, to = you)) {}?.text)
        assertEquals("Omar Haddad → you", promiseText(PageDetails(from = omar)) {}?.text)
        assertNull(promiseText(PageDetails()) {})
    }

    @Test
    fun aDayOfThisYearHasNoYearAndAnotherYearHasIt() {
        assertEquals("1 Dec", shortDay("2026-12-01", 2026))
        assertEquals("1 Dec 2025", shortDay("2025-12-01", 2026))
    }

    @Test
    fun aToolTaughtOnceOrMoreTimes() {
        assertEquals("once", learnedCount(PageLearned("Zulip", 1)))
        assertEquals("3 times", learnedCount(PageLearned("Zulip", 3)))
    }

    @Test
    fun aPersonIsAColleagueAtWork() {
        assertEquals("Colleague", kindLabel("person", MemorySpace.WORK))
        assertEquals("Person", kindLabel("person", MemorySpace.PERSONAL))
    }
}
