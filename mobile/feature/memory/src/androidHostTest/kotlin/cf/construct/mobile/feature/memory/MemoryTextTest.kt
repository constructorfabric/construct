package cf.construct.mobile.feature.memory

import kotlin.test.Test
import kotlin.test.assertEquals

class MemoryTextTest {
    @Test
    fun aPersonIsAColleagueAtWorkAndAPersonInPersonal() {
        assertEquals("Colleagues", tabLabel("person", MemorySpace.WORK))
        assertEquals("People", tabLabel("person", MemorySpace.PERSONAL))
        assertEquals("Projects", tabLabel("project", MemorySpace.WORK))
        assertEquals("Search colleagues…", searchHint("person", MemorySpace.WORK))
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
    fun theDueWordsFollowTheDays() {
        fun next(
            days: Int,
            tone: DueTone,
            due: String,
        ) = nextText(MemoryNext("Send it", due, tone, days))
        assertEquals("Send it · Overdue · was due 8 Jan", next(-2, DueTone.OVERDUE, "2026-01-08"))
        assertEquals("Send it · Due today", next(0, DueTone.SOON, "2026-01-10"))
        assertEquals("Send it · Due tomorrow", next(1, DueTone.SOON, "2026-01-11"))
        assertEquals("Send it · Due in 2 days · 12 Jan", next(2, DueTone.SOON, "2026-01-12"))
        assertEquals("Send it · Due 1 Feb", next(22, DueTone.LATER, "2026-02-01"))
        assertEquals("Send it", nextText(MemoryNext("Send it")))
    }

    @Test
    fun aDayOfAnotherYearShowsItsYear() {
        // Today is 10 Jan 2026: a day 48 days back is in 2025.
        assertEquals(
            "Send it · Overdue · was due 23 Nov 2025",
            nextText(MemoryNext("Send it", "2025-11-23", DueTone.OVERDUE, -48)),
        )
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
