package cf.construct.mobile.feature.chat

import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.identityName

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

/** What the greeting calls the person: the first word of their [identityName], or empty when there is none. */
internal fun MemoryFacts.firstName(): String = identityName().substringBefore(' ')
