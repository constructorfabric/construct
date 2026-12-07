package cf.construct.mobile.feature.chat

import cf.construct.mobile.core.model.MemoryFacts
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

private const val EVENING_FROM = 18
private const val MORNING_FROM = 5
private const val NOON = 12

/**
 * The first line of a new chat: the part of the day for [hour] (0 to 23), then [name] when the person has one. A
 * chat of the small hours says evening, as the design does.
 */
fun greeting(
    hour: Int,
    name: String,
): String {
    val part =
        when {
            hour < MORNING_FROM || hour >= EVENING_FROM -> "Good evening"
            hour < NOON -> "Good morning"
            else -> "Good afternoon"
        }
    return if (name.isBlank()) part else "$part, $name"
}

/**
 * What the greeting calls the person: the first word of the `name` of their identity in the linked profile, or empty
 * when the copy has no identity with a name. A fact that is only text is not read as a name.
 */
internal fun MemoryFacts.firstName(): String =
    facts
        .asSequence()
        .filter { it.entityKind == "identity" }
        .mapNotNull { ((it.value as? JsonObject)?.get("name") as? JsonPrimitive)?.takeIf { name -> name.isString } }
        .map { it.content.trim().substringBefore(' ') }
        .firstOrNull { it.isNotEmpty() }
        .orEmpty()
