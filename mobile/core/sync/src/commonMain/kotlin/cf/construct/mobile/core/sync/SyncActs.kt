package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionAct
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
}

// The suggestion is not open or a run goes on it already: what the person wanted is so, or cannot be had any more.
private val AS_WANTED = setOf("no open suggestion", "busy")
private val REFUSED_ACT = setOf("invalid sync request", "suggestions unavailable", "finished", "no run", "no folder")

/** The line that asks the computer for a press on the suggestion [id]. */
internal fun actRequest(
    id: String,
    act: SuggestionAct,
): JsonObject =
    buildJsonObject {
        when (act.kind) {
            ActKind.RUN -> {
                put("cmd", "sync-suggestion-run")
                put("id", id)
                put("option", act.option)
            }

            ActKind.CLOSE, ActKind.DISMISS -> {
                put("cmd", "sync-suggestion-settle")
                put("id", id)
                put("state", if (act.kind == ActKind.CLOSE) "closed" else "dismissed")
            }
        }
    }

/** What the computer did, from the [item] of its answer; one the phone cannot read comes with the list. */
private fun done(item: JsonElement?): ActAnswer {
    if (item == JsonNull) return ActAnswer.Done(null)
    return (item as? JsonObject)?.let(::suggestion)?.let { ActAnswer.Done(it) } ?: ActAnswer.Taken
}

/** Asks the computer to do [act] on the suggestion [id]. A reason the phone does not know is not shown: it waits. */
internal fun ComputerChannel.act(
    id: String,
    act: SuggestionAct,
): ActAnswer {
    val reply = ask(actRequest(id, act))
    if (reply["ok"] == JsonPrimitive(true)) return done(reply["suggestion"])
    val error = (reply["error"] as? JsonPrimitive)?.takeIf { it.isString }?.content
    return when {
        error == ERASING -> throw Cut()
        error in AS_WANTED -> ActAnswer.Taken
        error in REFUSED_ACT -> ActAnswer.Refused(error.orEmpty())
        else -> ActAnswer.Unavailable
    }
}
