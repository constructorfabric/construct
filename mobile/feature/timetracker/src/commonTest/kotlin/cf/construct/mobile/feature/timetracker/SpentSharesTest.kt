package cf.construct.mobile.feature.timetracker

import kotlin.test.Test
import kotlin.test.assertEquals

class SpentSharesTest {
    @Test
    fun theSharesOfAllTheRowsAreAHundred() {
        // Each rounded on its own: 47 + 32 + 9 + 6 + 5 + 2 = 101.
        val shares = wholePercents(listOf(1008, 680, 188, 128, 106, 40), 2150)
        assertEquals(100, shares.sum())
        assertEquals(listOf(47, 31, 9, 6, 5, 2), shares)
    }

    @Test
    fun rowsOfPartOfTheTimeShowThatPart() {
        assertEquals(listOf(33, 17), wholePercents(listOf(20, 10), 60))
    }

    @Test
    fun noTimeGivesNoShare() {
        assertEquals(listOf(0, 0), wholePercents(listOf(0, 0), 0))
    }
}
