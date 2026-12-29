package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.database.FORMAT_TYPES
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.put

/** The whole sync cannot go on now: the computer is erasing, or answered what a phone cannot use. */
internal class Cut : Exception("The sync was cut.")

/** One part cannot be had now (an error the computer gave for it); the sync goes on without it. */
internal class PartUnavailable : Exception("The computer cannot give this part now.")

/** The part changed while its pages were read: the pages do not fit together, and the part is read again. */
internal class PartChanged : Exception("The part changed while it was read.")

internal const val ERASING = "erasing"

/**
 * A call to the copy. A copy that cannot be read or written (a full disk, a damaged file) is not the computer's
 * fault and no reason to stop the checks: the sync is cut, the copy is as it was, and the next check tries
 * again. What the store says is dropped, because it can name what the copy holds.
 */
@Suppress("TooGenericExceptionCaught")
internal inline fun <T> stored(call: () -> T): T =
    try {
        call()
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: Exception) {
        throw Cut()
    }

/** What the computer answered to a command that lists: a page of items, and where the next one starts. */
internal class Page(
    val token: String?,
    val items: List<JsonObject>,
    val next: Int?,
    val changed: Boolean,
)

/** The pages of one part put together, with the token the computer gave for them. */
internal class Pages(
    val token: String,
    val items: List<JsonObject>,
)

/**
 * The answer of `sync-check`: a token for each part, and the marker of the computer's last erasure. [format] is the
 * version of the computer's sync format: a computer of format 1 has no deleted chats and takes nothing from the
 * phone, one of format 2 takes the phone's chats and turns, and one of format 3 takes its deletes too.
 */
internal class Check(
    val facts: String?,
    val dashboard: String?,
    val suggestions: String?,
    val reset: String?,
    val format: Int,
    /**
     * The token of each type the computer can give now, by the id of the type. A computer that has the chats by its
     * older commands ([typedChats] is false) has their token here too.
     */
    val types: Map<String, String> = emptyMap(),
    val typedChats: Boolean = false,
) {
    /** True when the computer takes objects of [type]. */
    fun takes(type: String): Boolean =
        if (typedChats || type !in CHATS_SENT) format >= FORMAT_TYPES else olderTakes(type, format)
}

private val CHATS_SENT = setOf(TURNS_TYPE, DELETE_TYPE)

/** The most bytes of one line the phone writes. The computer takes 16 KiB; the rest is left for what a different way of
 * writing the same text can add. */
internal const val MAX_PUSH_BYTES = 15 * 1024

/** The most bytes of an object given as a type: its line names the type too, and still is one the computer reads. */
internal const val MAX_PUT_BYTES = MAX_PUSH_BYTES + 256

private fun JsonObject.failure() {
    if (get("ok") == JsonPrimitive(true)) return
    // The computer's error texts are fixed words, but what is answered is never put into this phone's own text.
    throw if ((get("error") as? JsonPrimitive)?.content == ERASING) Cut() else PartUnavailable()
}

internal fun ComputerChannel.check(): Check {
    val reply = ask(buildJsonObject { put("cmd", "sync-check") })
    // A check that fails is not a part that fails: nothing can be said of the parts, so the sync is cut.
    if (reply["ok"] != JsonPrimitive(true)) throw Cut()
    val tokens = reply["tokens"] as? JsonObject ?: throw Cut()
    val types = reply["types"] as? JsonObject
    val typedChats = types != null && CHAT_TYPE in types
    val olderChats = tokens.text("chats")?.takeUnless { typedChats }?.let { mapOf(CHAT_TYPE to it) }
    return Check(
        facts = tokens.text("facts"),
        dashboard = tokens.text("dashboard"),
        suggestions = tokens.text("suggestions"),
        reset = reply.text("reset"),
        format = reply.number("format") ?: 1,
        types = types?.texts().orEmpty() + olderChats.orEmpty(),
        typedChats = typedChats,
    )
}

private fun JsonObject.texts(): Map<String, String> = keys.mapNotNull { key -> text(key)?.let { key to it } }.toMap()

internal fun ComputerChannel.page(
    command: String,
    after: Int,
    token: String?,
    id: String?,
): Page =
    page(
        buildJsonObject {
            put("cmd", command)
            if (after > 0) put("after", after)
            if (token != null) put("token", token)
            if (id != null) put("id", id)
        },
    )

internal fun ComputerChannel.page(request: JsonObject): Page {
    val reply = ask(request)
    reply.failure()
    val items = (reply["items"] as? JsonArray).orEmpty().filterIsInstance<JsonObject>()
    val next = (reply["next"] as? JsonPrimitive)?.takeIf { it !is JsonNull }?.intOrNull
    return Page(reply.text("token"), items, next, reply["changed"] == JsonPrimitive(true))
}

/**
 * Reads every page of a part, from position [from]. The token of the first page is held to on every later one,
 * so a part that changed meanwhile is [PartChanged] and not a mix of two states. A position that does not move
 * forward would loop for ever, and is a [Cut]. After each page, [onItems] is given how many of the items so far
 * are [counted] (all of them, unless a step counts only some kinds).
 */
internal fun ComputerChannel.pages(
    command: String,
    id: String? = null,
    from: Int = 0,
    token: String? = null,
    counted: (JsonObject) -> Boolean = { true },
    onItems: (Int) -> Unit = {},
): Pages =
    allPages(from, token, counted, onItems) { after, pinned ->
        page(command, after, pinned, id)
    }

/** Reads every page that [read] gives for a position and the token held to; see [pages]. */
internal fun allPages(
    from: Int = 0,
    token: String? = null,
    counted: (JsonObject) -> Boolean = { true },
    onItems: (Int) -> Unit = {},
    read: (Int, String?) -> Page,
): Pages {
    var after = from
    var pinned = token
    val items = mutableListOf<JsonObject>()
    var count = 0
    while (true) {
        val page = read(after, pinned)
        pinned = page.tokenHeldTo(pinned)
        items += page.items
        count += page.items.count(counted)
        onItems(count)
        val next = page.next ?: return Pages(pinned, items)
        if (next <= after) throw Cut()
        after = next
    }
}

/** The token of this page, once it is known to belong to the same state as the pages before it. */
private fun Page.tokenHeldTo(pinned: String?): String {
    val differs = pinned != null && token != null && token != pinned
    if (changed || differs) throw PartChanged()
    return token ?: throw Cut()
}

/** The dashboard's document and zone: one answer of its own, which is not counted in a page of items. */
internal class DocumentAnswer(
    val token: String,
    val document: JsonObject?,
    val zone: String,
)

internal fun ComputerChannel.document(): DocumentAnswer {
    val reply = ask(buildJsonObject { put("cmd", "sync-document") })
    reply.failure()
    return DocumentAnswer(
        token = reply.text("token") ?: throw Cut(),
        document = reply["document"] as? JsonObject,
        zone = reply.text("zone") ?: throw Cut(),
    )
}
