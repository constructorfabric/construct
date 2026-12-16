package cf.construct.mobile.core.feedback

import kotlinx.cinterop.ExperimentalForeignApi
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.usePinned
import platform.Foundation.NSData
import platform.posix.memcpy

/** The bytes of a screenshot, copied in one call: a retina PNG is megabytes, too many for one bridge call per byte. */
@OptIn(ExperimentalForeignApi::class)
fun screenshotBytes(data: NSData): ByteArray {
    val bytes = ByteArray(data.length.toInt())
    if (bytes.isNotEmpty()) bytes.usePinned { memcpy(it.addressOf(0), data.bytes, data.length) }
    return bytes
}
