package cf.construct.mobile.core.sync

import kotlin.test.Test
import kotlin.test.assertEquals

class SyncMinutesTest {
    @Test
    fun theWholeMinutesAddUpToTheTotal() {
        // Seven tasks of 21.6 minutes each make 151 minutes; rounding each would give 154.
        val whole = wholeMinutes(List(7) { 21.6 }, 151)
        assertEquals(151, whole.sum())
        assertEquals(listOf(21, 22), whole.distinct().sorted())
    }

    @Test
    fun theLargestFractionsGetTheMinutesLeft() {
        assertEquals(listOf(10, 6, 4), wholeMinutes(listOf(9.6, 5.5, 4.4), 20))
    }

    @Test
    fun withNoTotalEachIsRounded() {
        assertEquals(listOf(10, 5), wholeMinutes(listOf(9.6, 5.4), null))
    }
}
