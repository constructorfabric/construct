package cf.construct.mobile.android

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** The detector reads fake accelerometer values: gravity alone is 9.8 on the axis that points down. */
class ShakeDetectorTest {
    private val rest = Triple(0f, 0f, 9.8f)
    private val jolt = Triple(25f, 5f, 12f) // about 2.9 g

    private fun ShakeDetector.feed(
        sample: Triple<Float, Float, Float>,
        at: Long,
    ) = onSample(sample.first, sample.second, sample.third, at)

    @Test
    fun aPhoneAtRestOrCarriedGentlyDoesNotShake() {
        val detector = ShakeDetector()
        val fired = (0L until 5_000L step 20).count { detector.feed(rest, it) }
        assertEquals(0, fired)
        // Walking gives about 1.5 g.
        assertFalse((0L until 5_000L step 20).any { detector.onSample(2f, 3f, 14f, it) })
    }

    @Test
    fun threeJoltsInASecondAreAShake() {
        val detector = ShakeDetector()
        assertFalse(detector.feed(jolt, 0))
        assertFalse(detector.feed(rest, 50))
        assertFalse(detector.feed(jolt, 200))
        assertTrue(detector.feed(jolt, 400))
    }

    @Test
    fun oneJoltOrTwoAreNotAShake() {
        val detector = ShakeDetector()
        assertFalse(detector.feed(jolt, 0))
        assertFalse(detector.feed(jolt, 300))
        assertFalse(detector.feed(rest, 600))
    }

    @Test
    fun joltsSpreadOverMoreThanTheWindowAreNotAShake() {
        val detector = ShakeDetector()
        assertFalse(detector.feed(jolt, 0))
        assertFalse(detector.feed(jolt, 600))
        assertFalse(detector.feed(jolt, 1_300))
    }

    @Test
    fun samplesOfOneJoltCountOnce() {
        val detector = ShakeDetector()
        // A jolt lasts a few samples at the sensor's rate; they are one movement.
        assertFalse((0L until 60L step 10).any { detector.feed(jolt, it) })
    }

    @Test
    fun oneShakeFiresOnceAndTheDetectorIsQuietAfterIt() {
        val detector = ShakeDetector()
        assertTrue(listOf(0L, 200L, 400L).map { detector.feed(jolt, it) }.last())
        // The shake goes on, and a second one would need three more jolts after the quiet time.
        assertFalse(listOf(600L, 800L, 1_000L, 1_200L).any { detector.feed(jolt, it) })
        assertFalse(detector.feed(jolt, 2_000L))
        assertFalse(detector.feed(jolt, 2_200L))
        assertTrue(detector.feed(jolt, 2_400L))
    }

    @Test
    fun resetForgetsTheJoltsSoFar() {
        val detector = ShakeDetector()
        detector.feed(jolt, 0)
        detector.feed(jolt, 200)
        detector.reset()
        assertFalse(detector.feed(jolt, 400))
    }
}
