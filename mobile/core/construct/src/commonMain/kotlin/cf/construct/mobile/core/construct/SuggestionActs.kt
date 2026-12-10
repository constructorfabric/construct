package cf.construct.mobile.core.construct

import cf.construct.mobile.core.model.Outcome
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flowOf

/** How the person puts a suggestion away: closing a finished one makes it done, dismissing makes it vanish. */
enum class Settle { CLOSE, DISMISS }

/**
 * What the person does to a suggestion on the phone. Each call asks the paired computer, which does it (the
 * phone's copy changes only with what the computer answers), so each can fail for a reason the person can read.
 * A call that works leaves the suggestion in the copy as the computer keeps it now, so the page shows the result at
 * once, before the next sync.
 */
interface SuggestionActs {
    /**
     * Whether the paired computer takes these calls: true or false now, and again after each change. A computer too old
     * to take them (or one the phone has not synced with yet) is false, and the page offers none of them.
     */
    val available: Flow<Boolean>

    /** Closes or dismisses the suggestion [id]. A failure is a short phrase for the person, with no full stop. */
    suspend fun settle(
        id: String,
        how: Settle,
    ): Outcome<Unit>

    /**
     * Starts the option [option] of the suggestion [id] on the computer. It answers when the run is going, and does not
     * wait for it to end: the end comes with a later sync. A failure is a short phrase for the person, with no full
     * stop.
     */
    suspend fun run(
        id: String,
        option: String,
    ): Outcome<Unit>
}

/** A phone with nothing to offer: it takes no call, and offers none. */
object NoSuggestionActs : SuggestionActs {
    override val available: Flow<Boolean> = flowOf(false)

    override suspend fun settle(
        id: String,
        how: Settle,
    ): Outcome<Unit> = Outcome.Failed(UNAVAILABLE)

    override suspend fun run(
        id: String,
        option: String,
    ): Outcome<Unit> = Outcome.Failed(UNAVAILABLE)

    /** Why a call fails when the phone cannot make it. */
    const val UNAVAILABLE = "this phone cannot do it yet"
}
