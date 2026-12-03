package cf.construct.mobile.core.model

import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * One thing of the person's linked profile: a person, a project, a product, a commitment. [entityKind] is the
 * kind by its registered name on the computer (`project`, `identity`, ...), so a kind this app has no name for is
 * still shown.
 */
data class MemoryFact(
    /** The id of the thing on the computer. */
    val factId: String,
    val entityKind: String,
    /** The property by its plain key, such as `name`. */
    val property: String,
    /** The thing's fields as an object, or the JSON text of them when the computer had to cut them (see [cut]). */
    val value: JsonElement,
    /** When the thing was stored (RFC 3339). */
    val storedAt: String,
    /** `work` or `personal`, when the computer says. */
    val space: String? = null,
    /** The id of the thing this one belongs to, such as the project of a commitment. */
    val owner: String? = null,
    /** Whether the computer cut [value] because it was too long. */
    val cut: Boolean = false,
) {
    /**
     * What a plain list shows for the thing: a string as it is, the `name` of an object that has one (or else its
     * `title`), and any other value as its JSON text.
     */
    fun displayText(): String {
        val shown = (value as? JsonObject)?.let { it.text("name") ?: it.text("title") }
        return shown ?: (value as? JsonPrimitive)?.takeIf { it.isString }?.content ?: value.toString()
    }

    private fun JsonObject.text(key: String): String? = (get(key) as? JsonPrimitive)?.takeIf { it.isString }?.content
}

/** A link of the profile from one thing to another, of the kind [link], such as `works_on`. */
data class MemoryLink(
    val from: String,
    val link: String,
    val to: String,
    /** The link's own fields, or their JSON text when they were cut. */
    val fields: JsonElement,
)

/** A tool that taught the profile the thing [factId], and how many times. */
data class MemoryLearned(
    val factId: String,
    val tool: String,
    val count: Long,
)

/** The linked profile: its things, their links and where each was learned, with its version (null for none). */
data class MemoryFacts(
    val facts: List<MemoryFact>,
    val version: Long?,
    val links: List<MemoryLink> = emptyList(),
    val learned: List<MemoryLearned> = emptyList(),
)

/** The answer to "delete everything"; [running] is true when an erasure was already on. */
data class EraseStarted(
    val running: Boolean,
)
