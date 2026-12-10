package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerAccess
import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.connection.ComputerLink
import cf.construct.mobile.core.connection.ComputerReach
import cf.construct.mobile.core.construct.Settle
import cf.construct.mobile.core.construct.SuggestionActs
import cf.construct.mobile.core.database.CopyChanged
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.Suggestion
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** The first format of the computer that takes closing, dismissing and running a suggestion from the phone. */
internal const val FORMAT_ACT = 4

private const val NOT_OPEN = "no open suggestion"
private const val BUSY = "busy"
private const val FINISHED = "finished"

/** The computer's fixed reasons (see its `sync-suggestion-settle`) as a phrase for the person. */
private val REASONS =
    mapOf(
        "erasing" to "your computer is erasing everything",
        "suggestions unavailable" to "suggestions are off on your computer",
        NOT_OPEN to "it is not open any more",
        BUSY to "a run is going on it",
        FINISHED to "its run has finished",
        "no run" to "this cannot run from the phone",
        "no folder" to "your computer knows no folder to run it in",
        "cannot write" to "your computer could not save it",
    )

/** The reasons after which the list the phone holds is not what the computer has, so the phone reads it again. */
private val STALE = setOf(NOT_OPEN, BUSY, FINISHED)

internal const val COMPUTER_OLD = "Construct on your computer needs an update"
private const val COULD_NOT = "your computer could not do it"

/**
 * What the person does to a suggestion, sent to the paired computer, which does it. The answer is the suggestion as the
 * computer keeps it now, and goes into the copy at once. A refusal the list is behind (the suggestion is not open any
 * more, or a run is going on it) makes the phone read the list again, so the page shows what the computer has.
 *
 * Each call takes its [turns] before it writes to the copy, as a sync does: a sync that read the list before the call
 * never writes it over the answer.
 */
internal class PhoneSuggestionActs(
    private val computer: ComputerAccess,
    private val copy: CopyStore,
    private val turns: Mutex,
    private val dispatcher: CoroutineDispatcher,
) : SuggestionActs {
    override val available: Flow<Boolean> =
        copy
            .syncChanges()
            .conflate()
            .map { offered() }
            .distinctUntilChanged()

    /** True when the last sync saw a computer of a format that takes these calls. */
    @Suppress("TooGenericExceptionCaught")
    private suspend fun offered(): Boolean =
        withContext(dispatcher) {
            try {
                (copy.syncRecord().computerFormat ?: 0) >= FORMAT_ACT
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                false
            }
        }

    override suspend fun settle(
        id: String,
        how: Settle,
    ): Outcome<Unit> =
        act(id) {
            put("cmd", "sync-suggestion-settle")
            put("id", id)
            put("state", if (how == Settle.CLOSE) "closed" else "dismissed")
        }

    override suspend fun run(
        id: String,
        option: String,
    ): Outcome<Unit> =
        act(id) {
            put("cmd", "sync-suggestion-run")
            put("id", id)
            put("option", option)
        }

    private suspend fun act(
        id: String,
        request: JsonObjectBuilder.() -> Unit,
    ): Outcome<Unit> {
        if (!offered()) return Outcome.Failed(COMPUTER_OLD)
        val line = buildJsonObject(request)
        return turns.withLock {
            when (val reached = computer.reach { send(it, id, line) }) {
                is ComputerReach.Missed -> Outcome.Failed(missed(reached.link))
                is ComputerReach.Reached -> reached.value
            }
        }
    }

    private fun send(
        channel: ComputerChannel,
        id: String,
        line: JsonObject,
    ): Outcome<Unit> {
        val reply = channel.ask(line)
        if (reply["ok"] != JsonPrimitive(true)) {
            val error = (reply["error"] as? JsonPrimitive)?.takeIf { it.isString }?.content
            if (error in STALE) readAgain(channel)
            return Outcome.Failed(REASONS[error] ?: COULD_NOT)
        }
        val item = reply["suggestion"]
        val suggestion = (item as? JsonObject)?.let(::suggestion)
        when {
            // The computer keeps it in no list any more: the copy drops it.
            item == JsonNull -> keep(channel, id, null)
            // An item of the shape and the id the phone knows: it takes the place of the one held.
            suggestion != null && suggestion.id == id -> keep(channel, id, suggestion)
            // Anything else is not what the phone can show, and the list is read again.
            else -> readAgain(channel)
        }
        return Outcome.Ok(Unit)
    }

    /**
     * Writes the computer's answer into the copy. A copy that cannot be written (a full disk) or that moved on to
     * another computer is not a failure of the call, which the computer did: the next sync brings the list.
     */
    @Suppress("TooGenericExceptionCaught", "SwallowedException")
    private fun keep(
        channel: ComputerChannel,
        id: String,
        suggestion: Suggestion?,
    ) {
        try {
            copy.applySuggestionAnswer(channel.identity, id, suggestion)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: CopyChanged) {
            // Another computer was paired meanwhile.
        } catch (_: Exception) {
            // The copy cannot be written now.
        }
    }

    /** Reads the whole list of the computer into the copy. A list that cannot be had now is left to the next sync. */
    @Suppress("TooGenericExceptionCaught", "SwallowedException")
    private fun readAgain(channel: ComputerChannel) {
        try {
            copy.applySuggestionsRead(channel.identity, channel.suggestions())
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Cut) {
            // The computer cannot give the list now.
        } catch (_: PartChanged) {
            // The list changed while it was read.
        } catch (_: PartUnavailable) {
            // The computer cannot give the list now.
        } catch (_: CopyChanged) {
            // Another computer was paired meanwhile.
        } catch (_: Exception) {
            // The copy cannot be written now.
        }
    }

    private fun missed(link: ComputerLink): String =
        when (link) {
            ComputerLink.NoNetwork -> "this phone has no network connection"
            ComputerLink.NetworkPermission -> "this phone may not use the local network"
            ComputerLink.PhoneUpdate -> "this app needs an update"
            ComputerLink.ComputerUpdate -> COMPUTER_OLD
            ComputerLink.NotPaired -> "this phone is not paired with a computer"
            ComputerLink.StorageError, ComputerLink.Unreachable, ComputerLink.Connected -> "your computer is not reachable"
        }
}
