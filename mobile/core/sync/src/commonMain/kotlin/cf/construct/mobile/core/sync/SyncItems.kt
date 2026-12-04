package cf.construct.mobile.core.sync

import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryLearned
import cf.construct.mobile.core.model.MemoryLink
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull

/** What the copy shows for an item of a chat that this app cannot show: one line, and the chat goes on. */
const val UNKNOWN_ITEM_LINE = "Something here cannot be shown in this version of the app."

/**
 * A thing of the computer's linked profile, or null for one in a shape this app does not know. The `fact` items
 * that come before the profile are the old four-category facts: the copy no longer keeps them.
 */
internal fun thing(item: JsonObject): MemoryFact? =
    readOrNull {
        item.text("kind").takeIf { it == "thing" }.required()
        MemoryFact(
            factId = item.text("id").required(),
            entityKind = item.text("entity_kind").required(),
            property = item.text("property").required(),
            value = item["value"]?.takeUnless { it is JsonNull }.required(),
            storedAt = item.text("time").required(),
            space = item.text("space"),
            owner = item.text("owner"),
            cut = (item["cut"] as? JsonPrimitive)?.takeUnless { it.isString }?.booleanOrNull == true,
        )
    }

/**
 * An old four-category `fact` item as a thing, for a computer that sends no `thing` items (an agent from before the
 * linked profile, or a gear with no profile route): its facts are then the only profile it has.
 */
internal fun legacyFact(item: JsonObject): MemoryFact? =
    readOrNull {
        item.text("kind").takeIf { it == "fact" }.required()
        val kind = item.text("entity_kind").required().lowercase()
        MemoryFact(
            factId = item.text("id").required(),
            entityKind = kind,
            property = item.text("property").required(),
            value = item["value"]?.takeUnless { it is JsonNull }.required(),
            storedAt = item.text("time").required(),
        )
    }

/** A link between two things of the profile, or null for one in a shape this app does not know. */
internal fun link(item: JsonObject): MemoryLink? =
    readOrNull {
        item.text("kind").takeIf { it == "link" }.required()
        MemoryLink(
            from = item.text("from").required(),
            link = item.text("link").required(),
            to = item.text("to").required(),
            fields = item["fields"]?.takeUnless { it is JsonNull } ?: JsonObject(emptyMap()),
        )
    }

/** A tool that taught the profile a thing, or null for one in a shape this app does not know. */
internal fun learned(item: JsonObject): MemoryLearned? =
    readOrNull {
        item.text("kind").takeIf { it == "learned" }.required()
        MemoryLearned(
            factId = item.text("id").required(),
            tool = item.text("tool").required(),
            count =
                item
                    .number("count")
                    ?.takeIf { it >= 0 }
                    .required()
                    .toLong(),
        )
    }

/**
 * A chat of the computer as the list gives it: how many lines it has decides what is still to be read. [origin] says
 * where it began (`computer`, `phone` or `continued`). A chat that was deleted has a [deletedAt] and no lines; it is
 * empty when the computer says the chat was deleted and does not say when.
 */
internal class ChatHeader(
    val id: String,
    val title: String,
    val started: String,
    val count: Int,
    val origin: String?,
    val deletedAt: String?,
)

internal fun chatHeader(item: JsonObject): ChatHeader? =
    readOrNull {
        item.text("kind").takeIf { it == "chat" }.required()
        val deleted = (item["deleted"] as? JsonPrimitive)?.takeUnless { it.isString }?.booleanOrNull == true
        ChatHeader(
            id = item.text("id").required(),
            title = item.text("title").required(),
            started = item.text("started").required(),
            count = item.number("count")?.takeIf { it >= 0 }.required(),
            origin = item.text("origin"),
            deletedAt = item.text("deleted_at") ?: "".takeIf { deleted },
        )
    }

/** One line of a chat: its time, when it has one, and what the phone shows for it. */
internal class ChatLine(
    val time: String?,
    val message: ChatMessage,
)

/**
 * The line for one item of a chat. It is always one line, so the lines the copy holds are as many as the items
 * the computer counts: an item of a kind this app does not know, or one that lacks what it needs, is
 * [UNKNOWN_ITEM_LINE] and never stops a sync.
 */
internal fun chatLine(item: JsonObject): ChatLine {
    val time = item.text("time")
    val known =
        when (item.text("kind")) {
            "message" -> {
                val role =
                    when (item.text("role")) {
                        "user" -> ChatRole.USER
                        "assistant" -> ChatRole.ASSISTANT
                        else -> null
                    }
                val text = item.text("text")
                if (role != null && text != null) ChatMessage(role, text) else null
            }

            "tool" -> {
                item.text("line")?.let { ChatMessage(ChatRole.TOOL, it) }
            }

            else -> {
                null
            }
        }
    return ChatLine(time, known ?: ChatMessage(ChatRole.TOOL, UNKNOWN_ITEM_LINE))
}
