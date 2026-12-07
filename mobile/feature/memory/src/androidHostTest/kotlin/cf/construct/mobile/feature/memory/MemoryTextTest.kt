package cf.construct.mobile.feature.memory

import kotlin.test.Test
import kotlin.test.assertEquals

class MemoryTextTest {
    @Test
    fun aPersonIsAColleagueAtWorkAndAPersonInPersonal() {
        assertEquals("Colleagues", tabLabel("person", MemorySpace.WORK))
        assertEquals("People", tabLabel("person", MemorySpace.PERSONAL))
        assertEquals("Projects", tabLabel("project", MemorySpace.WORK))
        assertEquals("Colleagues · 3", sectionLabel("person", MemorySpace.WORK, 3))
    }

    @Test
    fun aKindWithNoNameIsItsKindInWordsInThePlural() {
        assertEquals("Workflows", tabLabel("workflow", MemorySpace.WORK))
        assertEquals("Coding standards", tabLabel("coding_standard", MemorySpace.WORK))
        assertEquals("Communication styles", tabLabel("communication-style", MemorySpace.WORK))
        assertEquals("Autonomy policys", tabLabel("autonomy_policy", MemorySpace.WORK))
        assertEquals("Open source hygienes", tabLabel("open_source_hygiene", MemorySpace.WORK))
        assertEquals("Process", tabLabel("process", MemorySpace.WORK))
    }

    @Test
    fun theSearchBoxSaysHowManyThingsItSearches() {
        assertEquals("Search 42 things Construct knows", searchHint(42))
        assertEquals("Search 1 thing Construct knows", searchHint(1))
    }

    @Test
    fun nothingFoundNamesWhatWasSearchedFor() {
        assertEquals("Construct doesn’t know anything about “zzz” yet.", nothingFoundText(" zzz "))
        assertEquals("Construct has forgotten everything here.", nothingFoundText("  "))
    }

    @Test
    fun theDueWordsFollowTheDays() {
        fun mark(
            days: Int,
            tone: DueTone,
            due: String,
        ) = dueMarkText(due, days, tone, 2026)
        assertEquals("Overdue · was due 8 Jan", mark(-2, DueTone.OVERDUE, "2026-01-08"))
        assertEquals("Due today", mark(0, DueTone.SOON, "2026-01-10"))
        assertEquals("Due tomorrow", mark(1, DueTone.SOON, "2026-01-11"))
        assertEquals("Due in 2 days · 12 Jan", mark(2, DueTone.SOON, "2026-01-12"))
        assertEquals("Due 1 Feb", mark(22, DueTone.LATER, "2026-02-01"))
    }

    @Test
    fun aDayOfAnotherYearShowsItsYear() {
        // Today is 10 Jan 2026: a day 48 days back is in 2025.
        assertEquals("Overdue · was due 23 Nov 2025", dueMarkText("2025-11-23", -48, DueTone.OVERDUE, 2026))
    }

    @Test
    fun theAgoWords() {
        assertEquals("Just now", agoText(Ago(AgoUnit.NOW)))
        assertEquals("5 min ago", agoText(Ago(AgoUnit.MINUTES, 5)))
        assertEquals("2 h ago", agoText(Ago(AgoUnit.HOURS, 2)))
        assertEquals("Yesterday", agoText(Ago(AgoUnit.YESTERDAY)))
        assertEquals("3 days ago", agoText(Ago(AgoUnit.DAYS, 3)))
        assertEquals("Last week", agoText(Ago(AgoUnit.LAST_WEEK)))
        assertEquals("3 weeks ago", agoText(Ago(AgoUnit.WEEKS, 3)))
        assertEquals("1 Sep 2025", agoText(Ago(AgoUnit.DATE, date = "2025-09-01")))
    }
}
