package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerChannel
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * An older computer has one command for its whole Memory: the old facts, then the things, the links and what taught
 * them, all in one list. The things are asked with it, and what comes beside them is kept here until it is asked for,
 * which is after the last page of the things.
 *
 * A list with no thing comes from a computer that cannot serve the linked profile. Its facts are then the only profile
 * it has, and are given as things, so the copy is not left empty (and not stuck empty under the token of that list).
 */
internal class OlderMemory(
    private val computer: ComputerChannel,
) : ComputerChannel by computer {
    private val kept = KeptItems()

    override fun ask(request: JsonObject): JsonObject =
        when (request.text("type").takeIf { request.text("cmd") == OBJECTS }) {
            THING_TYPE -> things(request)
            LINK_TYPE -> kept.answer(request, "link") { it - "kind" }
            LEARNED_TYPE -> kept.answer(request, "learned", ::learnedBody)
            else -> computer.ask(request)
        }

    private fun things(request: JsonObject): JsonObject {
        val page = computer.ask(request.list("sync-facts"))
        kept.take(request, page)
        val last = page.number("next") == null
        val facts = if (last && kept.of("thing").isEmpty()) kept.of("fact").map(::factAsThing) else emptyList()
        return page.asObjects { items -> items.filter { it.isOf("thing") }.ifEmpty { facts } }
    }
}

private fun learnedBody(item: JsonObject) = item - "kind" - "id" + listOfNotNull(item["id"]?.let { "thing" to it })

/** An old fact names its kind with a capital, which a thing does not. */
private fun factAsThing(item: JsonObject): JsonObject {
    val kind = item.text("entity_kind")?.lowercase() ?: return item
    return JsonObject(item + ("entity_kind" to JsonPrimitive(kind)))
}
