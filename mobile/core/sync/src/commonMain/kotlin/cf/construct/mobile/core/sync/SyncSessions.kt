package cf.construct.mobile.core.sync

import cf.construct.mobile.core.model.SessionGroup
import cf.construct.mobile.core.model.SessionSpan
import cf.construct.mobile.core.model.TrackerSession
import cf.construct.mobile.core.model.TrackerSessions
import cf.construct.mobile.core.model.TrackerSpan
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.longOrNull

/** The sessions behind a period of the Time tracker, with the span and start of the period they belong to. */
internal fun trackerSessions(item: JsonObject): Pair<Pair<TrackerSpan, String>, TrackerSessions>? =
    readOrNull {
        item.text("kind").takeIf { it == "tracker-sessions" }.required()
        val span = enumOf<TrackerSpan>(item.text("period")).required()
        val start = item.text("start").required()
        val base = (item["base"] as? JsonPrimitive)?.longOrNull.required()
        val sessions = (item["sessions"] as? JsonArray ?: JsonArray(emptyList())).mapNotNull(::trackerSession)
        val groups =
            (item["groups"] as? JsonObject ?: JsonObject(emptyMap())).mapValues { (_, rows) ->
                (rows as? JsonArray ?: JsonArray(emptyList())).mapNotNull { sessionGroup(it, sessions.size) }
            }
        val cut = (item["cut"] as? JsonPrimitive)?.booleanOrNull == true
        (span to start) to TrackerSessions(base, sessions, groups, cut)
    }

/** The texts of a JSON array, or null when it is no array or one of them is no text. */
private fun texts(element: JsonElement): List<String>? =
    (element as? JsonArray)?.map { (it as? JsonPrimitive)?.takeIf { p -> p.isString }?.content ?: return null }

/** The whole numbers of a JSON array, or null when it is no array or one of them is no whole number. */
private fun wholes(element: JsonElement): List<Long>? =
    (element as? JsonArray)?.map { (it as? JsonPrimitive)?.longOrNull ?: return null }

private fun trackerSession(row: JsonElement): TrackerSession? =
    texts(row)?.takeIf { it.size == PARTS }?.let { TrackerSession(it[0], it[1], it[2], it[LAST]) }

private fun sessionGroup(
    row: JsonElement,
    sessions: Int,
): SessionGroup? {
    val pair = row as? JsonArray
    val name = (pair?.getOrNull(0) as? JsonPrimitive)?.takeIf { it.isString }?.content ?: return null
    val spans =
        (pair.getOrNull(1) as? JsonArray ?: JsonArray(emptyList())).mapNotNull { span ->
            wholes(span)
                ?.takeIf { it.size == PARTS && it[0] in 0L until sessions }
                ?.let { SessionSpan(it[0].toInt(), it[1], it[2], it[LAST].toInt()) }
        }
    return SessionGroup(name, spans)
}

/** A session and a span each have four parts. */
private const val PARTS = 4
private const val LAST = 3
