package cf.construct.mobile.android

import android.hardware.SensorManager
import kotlin.math.sqrt

/**
 * Tells a shake from the accelerometer's samples. A sample whose force, gravity included, is over 2.7 times
 * the force of gravity is a jolt; three jolts at least 100 ms apart, all inside one second, are a
 * shake. After a shake the detector is quiet for 1.5 s, so one shake opens one sheet.
 *
 * It reads numbers only and knows no sensor, so a test feeds it fake values and times.
 */
internal class ShakeDetector {
    private val joltTimes = ArrayDeque<Long>()
    private var quietUntil = Long.MIN_VALUE

    /** Takes one sample, in m/s² on each axis, taken at [timeMillis]; true when this sample completes a shake. */
    fun onSample(
        x: Float,
        y: Float,
        z: Float,
        timeMillis: Long,
    ): Boolean {
        val force = sqrt(x * x + y * y + z * z) / SensorManager.GRAVITY_EARTH
        val newJolt =
            timeMillis >= quietUntil &&
                force > THRESHOLD_G &&
                (joltTimes.isEmpty() || timeMillis - joltTimes.last() >= JOLT_GAP_MILLIS)
        if (!newJolt) return false
        while (joltTimes.isNotEmpty() && timeMillis - joltTimes.first() > WINDOW_MILLIS) joltTimes.removeFirst()
        joltTimes.addLast(timeMillis)
        val shaken = joltTimes.size >= JOLTS_NEEDED
        if (shaken) {
            joltTimes.clear()
            quietUntil = timeMillis + QUIET_MILLIS
        }
        return shaken
    }

    /** Forgets the jolts so far, as when the phone is put down and picked up again. */
    fun reset() {
        joltTimes.clear()
        quietUntil = Long.MIN_VALUE
    }

    private companion object {
        const val THRESHOLD_G = 2.7f
        const val JOLTS_NEEDED = 3
        const val WINDOW_MILLIS = 1_000L
        const val JOLT_GAP_MILLIS = 100L
        const val QUIET_MILLIS = 1_500L
    }
}
