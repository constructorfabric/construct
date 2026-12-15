package cf.construct.mobile.android

import android.content.Context
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.useExampleMemory
import java.io.File

/** The file in the app's files folder that asks a debug build for the example profile. */
internal const val EXAMPLE_MEMORY_FILE = "example-memory"

/**
 * A design review asks for the Memory tab with the data of the design prototype by putting the file
 * [EXAMPLE_MEMORY_FILE] in the app's files folder (`adb shell run-as <app id> touch files/example-memory`). Its days
 * are counted from now, so it is written over the copy's profile at each launch while the file is there.
 */
internal fun useExampleMemoryIfAsked(
    context: Context,
    store: CopyStore,
) {
    if (File(context.filesDir, EXAMPLE_MEMORY_FILE).exists()) store.useExampleMemory()
}
