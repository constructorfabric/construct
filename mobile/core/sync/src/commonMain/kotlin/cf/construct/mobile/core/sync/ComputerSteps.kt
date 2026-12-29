package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerAccess
import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.connection.ComputerReach
import cf.construct.mobile.core.construct.StepsReader
import cf.construct.mobile.core.model.MAX_STEPS
import cf.construct.mobile.core.model.StepKind
import cf.construct.mobile.core.model.SuggestionStep
import cf.construct.mobile.core.model.SuggestionSteps
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * Asks the paired computer for the steps of a run (`sync-suggestion-steps`), on a channel of its own: neither it nor a
 * sync waits for the other. It writes nothing to the copy, and no text of a step is put into a log or an error.
 */
class ComputerSteps(
    private val computer: ComputerAccess,
) : StepsReader {
    override suspend fun steps(
        id: String,
        after: Int,
    ): SuggestionSteps? = (computer.reach { it.steps(id, after) } as? ComputerReach.Reached)?.value
}

/** An answer is one line, so many steps come in several; what came before one that says no is given. */
private fun ComputerChannel.steps(
    id: String,
    after: Int,
): SuggestionSteps? {
    var held: SuggestionSteps? = null
    var more = true
    // Each answer has a step at least, and the computer keeps no more of them than this.
    repeat(MAX_STEPS) {
        if (more) {
            val reply = ask(stepsRequest(id, held?.last ?: after))
            val page = stepsOf(reply)
            held = page?.let { held?.then(it) ?: it } ?: held
            more = page != null && reply["more"] == JsonPrimitive(true)
        }
    }
    return held
}

private fun stepsRequest(
    id: String,
    after: Int,
) = buildJsonObject {
    put("cmd", "sync-suggestion-steps")
    put("id", id)
    put("after", after)
}

private fun stepsOf(reply: JsonObject): SuggestionSteps? =
    if (reply["ok"] != JsonPrimitive(true)) {
        null
    } else {
        readOrNull {
            SuggestionSteps(
                running = reply["running"] == JsonPrimitive(true),
                session = reply.text("session").orEmpty(),
                last = reply.number("last").required(),
                entries = reply.items("entries").mapNotNull(::step),
            )
        }
    }

/** A step of a kind this app does not know is left out, as every item of a later computer is. */
private fun step(item: JsonObject): SuggestionStep? =
    readOrNull {
        SuggestionStep(
            number = item.number("seq").required(),
            kind = enumOf<StepKind>(item.text("kind")).required(),
            text = item.text("text").required(),
        )
    }
