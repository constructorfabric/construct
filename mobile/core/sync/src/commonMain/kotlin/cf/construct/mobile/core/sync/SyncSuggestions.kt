package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.database.SuggestionsUpdate
import cf.construct.mobile.core.model.RunStatus
import cf.construct.mobile.core.model.STATE_CLOSED
import cf.construct.mobile.core.model.STATE_OPEN
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionAsk
import cf.construct.mobile.core.model.SuggestionChoice
import cf.construct.mobile.core.model.SuggestionFact
import cf.construct.mobile.core.model.SuggestionLink
import cf.construct.mobile.core.model.SuggestionPending
import cf.construct.mobile.core.model.SuggestionRun
import cf.construct.mobile.core.model.SuggestionTask
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull

/**
 * The suggestions of the computer: one small list, read whole. They have no step of their own on the first copy's
 * page: the person waits for the facts, the chats and the dashboard, and the list comes with them.
 */
internal fun ComputerChannel.suggestions(): SuggestionsUpdate {
    val read = pages("sync-suggestions")
    return SuggestionsUpdate(read.token, read.items.mapNotNull(::suggestion))
}

/**
 * A suggestion of the computer in the types of the phone, or null for an item that is not a suggestion, has no id, or
 * has a state the phone has no word for. The computer sends two states, open and closed; a third one is a newer word
 * and the item is left out, not shown in a list it may not belong to. A choice, a link or a fact in a shape the phone
 * does not know is left out and the rest of the suggestion stays: the computer may add words, and an older phone shows
 * what it can read.
 *
 * A card that was cut down to its id and state (the computer's last way to fit a big one in a line) has no run, so
 * the phone cannot tell that it is in progress: an open one shows in New and a closed one in Done.
 */
internal fun suggestion(item: JsonObject): Suggestion? {
    val id = item.text("id").takeIf { item.text("kind") == "suggestion" } ?: return null
    return suggestion(id, item)
}

/** The suggestion [id] from its fields, whichever way they came. */
internal fun suggestion(
    id: String,
    item: JsonObject,
): Suggestion? =
    readOrNull {
        val state = item.text("state").takeIf { it == STATE_OPEN || it == STATE_CLOSED }.required()
        // A card that was cut down to its id and state has nothing more to show, but it is still a card.
        Suggestion(
            id = id,
            ask = enumOf<SuggestionAsk>(item.text("ask")) ?: SuggestionAsk.REQUEST,
            from = item.text("from").orEmpty(),
            what = item.text("what").orEmpty(),
            line = item.text("line").orEmpty(),
            source = item.text("source").orEmpty(),
            time = item.text("time").orEmpty(),
            quote = item.text("quote").orEmpty(),
            state = state,
            choices = item.items("choices").mapNotNull(::suggestionChoice),
            links = item.items("links").mapNotNull(::suggestionLink),
            facts = item.items("facts").mapNotNull(::suggestionFact),
            task = (item["task"] as? JsonObject)?.let(::suggestionTask),
            run = (item["run"] as? JsonObject)?.let(::suggestionRun),
            logged = item.text("logged"),
            pending = item.items("pending").mapNotNull(::suggestionPending),
            unsure = (item["unsure"] as? JsonPrimitive)?.booleanOrNull == true,
            cut = (item["cut"] as? JsonPrimitive)?.booleanOrNull == true,
        )
    }

private fun suggestionChoice(item: JsonObject): SuggestionChoice? =
    readOrNull {
        SuggestionChoice(
            item.text("id").required(),
            item.text("label").required(),
            item.text("does").orEmpty(),
        )
    }

private fun suggestionLink(item: JsonObject): SuggestionLink? =
    readOrNull { SuggestionLink(item.text("id").required(), item.text("name").required()) }

private fun suggestionFact(item: JsonObject): SuggestionFact? =
    readOrNull {
        SuggestionFact(
            item.text("kind").required(),
            item.text("name").required(),
            item.text("link").orEmpty(),
        )
    }

private fun suggestionTask(item: JsonObject): SuggestionTask? =
    readOrNull { SuggestionTask(item.text("id").required(), item.text("link").orEmpty()) }

private fun suggestionPending(item: JsonObject): SuggestionPending? =
    readOrNull {
        SuggestionPending(
            item.text("ticket").required(),
            item.text("day").required(),
            item.number("minutes").required(),
        )
    }

private fun suggestionRun(item: JsonObject): SuggestionRun? =
    readOrNull {
        SuggestionRun(
            status = enumOf<RunStatus>(item.text("status")).required(),
            option = item.text("option").orEmpty(),
            message = item.text("message").orEmpty(),
            skills = (item["skills"] as? JsonArray).orEmpty().mapNotNull { skill -> skill.skillName() },
            sessionBegan = (item["began"] as? JsonPrimitive)?.booleanOrNull == true,
            replyFailed = item.text("reply_failed").orEmpty(),
        )
    }

/** The name of a skill: the computer sends the names as strings, and anything else in the list is not a name. */
private fun JsonElement.skillName(): String? = (this as? JsonPrimitive)?.takeIf { it.isString }?.content
