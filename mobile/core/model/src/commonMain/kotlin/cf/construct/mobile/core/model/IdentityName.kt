package cf.construct.mobile.core.model

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * The `name` of the first identity in the linked profile that has one, trimmed, or empty when the copy has no identity
 * with a name. A fact that is only text is not read as a name.
 */
fun MemoryFacts.identityName(): String =
    facts
        .asSequence()
        .filter { it.entityKind == "identity" }
        .mapNotNull { ((it.value as? JsonObject)?.get("name") as? JsonPrimitive)?.takeIf { name -> name.isString } }
        .map { it.content.trim() }
        .firstOrNull { it.isNotEmpty() }
        .orEmpty()
