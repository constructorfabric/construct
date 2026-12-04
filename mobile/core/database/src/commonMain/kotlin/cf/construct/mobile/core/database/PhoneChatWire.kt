package cf.construct.mobile.core.database

import cf.construct.mobile.core.construct.NO_CHAT_MODEL
import cf.construct.mobile.core.keys.ProviderSettings
import cf.construct.mobile.core.model.ChatEvent
import cf.construct.mobile.core.model.ChatInput
import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.MemoryFacts
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject

/** Where a chat began, as the computer's list says it: on the phone, on the computer, or continued on the phone. */
internal const val PHONE_ORIGIN = "phone"
const val COMPUTER_ORIGIN = "computer"
internal const val CONTINUED_ORIGIN = "continued"

/** A chat of the computer whose lines the copy has not read with their times yet: the computer cannot find its end. */
internal const val NOT_COPIED_YET = "this conversation is still being copied from the computer"

internal class PhoneRecord(
    val session: String,
    val time: String,
    val message: ChatMessage?,
) {
    companion object {
        fun read(line: String): PhoneRecord {
            val record = Json.parseToJsonElement(line).jsonObject
            val message =
                if (record.text("kind") == "turn") {
                    ChatMessage(ChatRole.valueOf(record.text("role").uppercase()), record.text("text"))
                } else {
                    null
                }
            return PhoneRecord(record.text("session"), record.text("time"), message)
        }
    }
}

/**
 * The turns of a chat the computer holds, as the chat core reads them from a history: the lines of the copy that
 * the people said, in order. The core takes the next time after the latest it finds, and ignores one that does
 * not parse.
 */
internal fun turnRecords(
    conversation: String,
    lines: List<StoredLine>,
): List<String> =
    lines.filter { it.role != ChatRole.TOOL }.map {
        buildJsonObject {
            put("kind", "turn")
            put("tool", "chat")
            put("session", conversation)
            put("time", it.time.orEmpty())
            put("folder", "")
            put("role", it.role.name.lowercase())
            put("text", it.text)
        }.toString()
    }

internal fun answerRequest(
    input: ChatInput,
    settings: ProviderSettings,
    history: List<String>,
    facts: MemoryFacts,
): String =
    buildJsonObject {
        putJsonObject("model") {
            put("base_url", settings.address)
            put("model", settings.model)
            put("api_key", settings.key)
        }
        putJsonObject("request") {
            put("conversation", input.conversation)
            put("message", input.message)
        }
        putJsonArray("history") {
            history.forEach { add(Json.parseToJsonElement(it)) }
        }
        put("profile", profile(facts))
    }.toString()

/**
 * The linked profile in the shape the chat core reads from the computer's own profile route: the things by kind,
 * each with its property, value and the time it was stored. The core renders one line per thing, so the links and
 * where each thing was learned are not sent.
 */
private fun profile(facts: MemoryFacts): JsonObject =
    buildJsonObject {
        putJsonArray("categories") {
            facts.facts.groupBy { it.entityKind }.forEach { (kind, thingsOfKind) ->
                add(
                    buildJsonObject {
                        put("entity_kind", kind)
                        putJsonArray("facts") {
                            thingsOfKind.forEach { thing ->
                                add(
                                    buildJsonObject {
                                        put("fact_id", thing.factId)
                                        put("property", thing.property)
                                        put("value", thing.value)
                                        thing.owner?.let { put("owner", it) }
                                        put("stored_at", thing.storedAt)
                                    },
                                )
                            }
                        }
                    },
                )
            }
        }
    }

internal fun chatEvent(line: String): ChatEvent {
    val event = Json.parseToJsonElement(line).jsonObject
    return when (event.text("event")) {
        "start" -> ChatEvent.Start(event.text("conversation"))
        "delta" -> ChatEvent.Delta(event.text("text"))
        "tool" -> ChatEvent.Tool(event.text("line"))
        "done" -> ChatEvent.Done(event["stopped"]?.jsonPrimitive?.booleanOrNull ?: false)
        "error" -> ChatEvent.Error(event.text("reason").let { if (it == "no model") NO_CHAT_MODEL else it })
        else -> error("unknown chat event")
    }
}

private fun JsonObject.text(key: String): String = getValue(key).jsonPrimitive.content
