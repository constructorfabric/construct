package cf.construct.mobile.feature.memory

import kotlin.test.Test
import kotlin.test.assertEquals

class TrackedTextTest {
    @Test
    fun timeIsWordedAsTheTimeTrackerWordsIt() {
        assertEquals("0 min", trackerTime(0))
        assertEquals("45 min", trackerTime(45))
        assertEquals("4 h", trackerTime(240))
        assertEquals("1 h 5 min", trackerTime(65))
    }

    @Test
    fun theWeeksAreWordedWithThisWeekFirst() {
        assertEquals("this week 2 h, last week 45 min", weeksText(TrackedWeeks(thisWeek = 120, lastWeek = 45)))
    }

    @Test
    fun aListSaysHowManyMoreThereAre() {
        assertEquals("A, B, C, +2 more", peekText(listOf("A", "B", "C"), 2))
        assertEquals("A, B", peekText(listOf("A", "B"), 0))
        assertEquals("Atlas 1 h 30 min", linkText(TrackedLink("p1", "Atlas", 90)))
    }

    @Test
    fun aTaskSaysWhatItNamesAndItsTime() {
        assertEquals("Planning · AT-1 · 2 h", taskDetails(PageTrackedTask("Plan", 120, listOf("Planning", "AT-1"))))
        assertEquals("30 min", taskDetails(PageTrackedTask("Plan", 30, emptyList())))
    }
}
