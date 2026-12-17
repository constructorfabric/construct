package cf.construct.mobile.android

import android.content.Context
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager

/**
 * Listens to the accelerometer while the app is on screen and calls [onShake] when the [detector] sees a shake. A
 * phone without the sensor never shakes. [start] and [stop] go with the activity's resume and pause, so the sensor is
 * off while the app is not shown.
 */
internal class ShakeListener(
    context: Context,
    private val onShake: () -> Unit,
) : SensorEventListener {
    private val detector = ShakeDetector()
    private val manager = context.getSystemService(SensorManager::class.java)
    private val accelerometer = manager.getDefaultSensor(Sensor.TYPE_ACCELEROMETER)

    fun start() {
        detector.reset()
        if (accelerometer != null) manager.registerListener(this, accelerometer, SensorManager.SENSOR_DELAY_GAME)
    }

    fun stop() {
        manager.unregisterListener(this)
    }

    override fun onSensorChanged(event: SensorEvent) {
        val (x, y, z) = event.values
        // The event's clock is in nanoseconds since boot.
        if (detector.onSample(x, y, z, event.timestamp / NANOS_PER_MILLI)) onShake()
    }

    override fun onAccuracyChanged(
        sensor: Sensor?,
        accuracy: Int,
    ) = Unit

    private companion object {
        const val NANOS_PER_MILLI = 1_000_000L
    }
}
