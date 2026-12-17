package cf.construct.mobile.android

import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import androidx.annotation.WorkerThread
import java.io.ByteArrayOutputStream

/** A screen as it was drawn, kept until it is encoded: drawing is the main thread's, encoding a PNG is not. */
internal fun interface Capture {
    @WorkerThread
    fun png(): ByteArray?
}

/** The screenshot a feedback carries by default: the window as the person sees it when they shake the phone. */
internal object FeedbackScreenshot {
    /**
     * Draws [view] as it is now, or returns null when it has no size. Call it on the main thread. A camera preview
     * (the pairing page's scanner) is a surface that `View.draw` does not paint: it comes out as a black rectangle,
     * which is accepted, since the rest of the page is there and the person can remove the screenshot.
     */
    fun capture(view: View): Capture? {
        if (view.width <= 0 || view.height <= 0) return null
        val bitmap = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
        view.draw(Canvas(bitmap))
        return Capture { encode(bitmap) }
    }

    @WorkerThread
    private fun encode(bitmap: Bitmap): ByteArray =
        try {
            ByteArrayOutputStream().use { out ->
                bitmap.compress(Bitmap.CompressFormat.PNG, PNG_QUALITY, out)
                out.toByteArray()
            }
        } finally {
            bitmap.recycle()
        }

    // A PNG is lossless; the number is ignored.
    private const val PNG_QUALITY = 100
}
