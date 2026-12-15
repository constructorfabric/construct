package cf.construct.mobile.android

import android.content.Context
import cf.construct.mobile.core.database.CopyStore

/** Release builds never show the example profile. */
@Suppress("UNUSED_PARAMETER")
internal fun useExampleMemoryIfAsked(
    context: Context,
    store: CopyStore,
) = Unit
