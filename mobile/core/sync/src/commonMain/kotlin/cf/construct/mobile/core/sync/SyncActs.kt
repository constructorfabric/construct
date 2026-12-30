package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.database.FORMAT_WORDS
import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.WaitingAct
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** The first format of the computer that takes a close, a dismiss and a run of a suggestion from the phone. */
internal const val FORMAT_ACT = 4

/** What the computer answered to a press on a suggestion. */
internal sealed interface ActAnswer {
    /** The computer did it, and keeps the suggestion as [now]: null when it is in no list any more. */
    class Done(
        val now: Suggestion?,
    ) : ActAnswer

    /** It is as the press wanted already, or cannot be had any more: the press does not wait any more. */
    data object Taken : ActAnswer

    /** The computer will not do it, for [reason] (the computer's own word, never the person's text). Others go on. */
    class Refused(
        val reason: String,
    ) : ActAnswer

    /** The computer cannot take it now (busy, cannot save): the press stays and goes at a later sync. */
    data object Unavailable : ActAnswer

    /** The computer works on it: the press stays, and is sent again to hear the end. The ones after it go on. */
    data object Working : ActAnswer
}

// The suggestion is not open or a run goes on it already: what the person wanted is so, or cannot be had any more.
private val AS_WANTED = setOf("no open suggestion", "busy")
private val REFUSED_ACT = setOf(INVALID, "suggestions unavailable", "finished", "no run", "no folder", "not kept")

// The person's words are not in what the computer did, so they are not dropped for either of these.
private val REFUSED_WORDS = REFUSED_ACT + AS_WANTED + setOf("has option", "no run to reply to", "reply elsewhere")

/** The line that asks the computer of this [format] for the press that waits. */
internal fun actRequest(
    waiting: WaitingAct,
    format: Int,
): JsonObject =
    buildJsonObject {
        val act = waiting.act
        val command =
            when (act.kind) {
                ActKind.RUN -> "run"
                ActKind.INSTRUCT -> "instruct"
                ActKind.REPLY -> "reply"
                ActKind.CLOSE, ActKind.DISMISS -> "settle"
            }
        put("cmd", "sync-suggestion-$command")
        put("id", waiting.suggestionId)
        when (act.kind) {
            ActKind.RUN -> put("option", act.option)
            ActKind.INSTRUCT -> put("instruction", act.words)
            ActKind.REPLY -> put("reply", act.words)
            ActKind.CLOSE -> put("state", "closed")
            ActKind.DISMISS -> put("state", "dismissed")
        }
        // Closing twice is as closing once; an older computer takes no key it does not know.
        val runs = act.kind != ActKind.CLOSE && act.kind != ActKind.DISMISS
        if (runs && format >= FORMAT_WORDS && waiting.press.isNotEmpty()) put("press", waiting.press)
    }

/** What the computer did, from the [item] of its answer; one the phone cannot read comes with the list. */
private fun done(item: JsonElement?): ActAnswer {
    if (item == JsonNull) return ActAnswer.Done(null)
    return (item as? JsonObject)?.let(::suggestion)?.let { ActAnswer.Done(it) } ?: ActAnswer.Taken
}

/**
 * Asks the computer of this [format] to do the press that waits. A reason the phone does not know is not shown: it
 * waits. A line longer than the computer reads is not sent: it would cut this sync and every one after it.
 */
internal fun ComputerChannel.act(
    waiting: WaitingAct,
    format: Int,
): ActAnswer {
    val request = actRequest(waiting, format)
    val reply = if (request.toString().encodeToByteArray().size > MAX_PUSH_BYTES) null else ask(request)
    return when {
        reply == null -> ActAnswer.Refused(INVALID)
        reply["ok"] == JsonPrimitive(true) -> done(reply["suggestion"])
        else -> notDone(reply.text("error").orEmpty(), withWords = waiting.act.words.isNotEmpty())
    }
}

/** What the [reason] of the computer means for the press. */
internal fun notDone(
    reason: String,
    withWords: Boolean,
): ActAnswer =
    when (reason) {
        ERASING -> throw Cut()
        in (if (withWords) REFUSED_WORDS else REFUSED_ACT) -> ActAnswer.Refused(reason)
        in AS_WANTED -> ActAnswer.Taken
        "adding" -> ActAnswer.Working
        else -> ActAnswer.Unavailable
    }
