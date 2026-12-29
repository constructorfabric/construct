package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerAccess
import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.connection.ComputerLink
import cf.construct.mobile.core.connection.ComputerLost
import cf.construct.mobile.core.connection.ComputerReach
import cf.construct.mobile.core.database.FORMAT_TYPES
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

/**
 * A computer that answers the sync commands as the agent does (the format is in `agent/src/phone/sync.rs`): a
 * token for each part that changes with the part, pages of [pageSize] items, a `changed` answer for a page asked
 * with the token of an older state, a reset marker, and the error `erasing`. It takes the phone's turns and deletes
 * as the agent does of [format] 2 and 3: a resend adds nothing, a chat both sides wrote is forked, a deleted chat
 * stays in the list with no lines.
 */
class FakeComputer(
    var identity: String = "computer-a",
) : ComputerAccess {
    var facts = listOf<JsonObject>()
    var chats = linkedMapOf<String, FakeChat>()
    var numbers = listOf<JsonObject>()

    /** The `suggestion` items of the computer; null is a computer that has no suggestions to give (an older one). */
    var suggestions: List<JsonObject>? = null
    var document: JsonObject? = null
    var zone = "Europe/Berlin"
    var reset: String? = "marker-1"
    var erasing = false
    var pageSize = 2

    /** The version of the sync format the computer says it has: 2 takes pushes, 3 takes deletes too. */
    var format = 3

    /** Set to make the computer unreachable for the reason; nothing is run then. */
    var missed: ComputerLink? = null

    /** The commands that answer an error of their own, as the agent does for a part it cannot read now. */
    var failing = setOf<String>()

    /** The words the computer puts in the error of a command in [failing]. */
    var errorText = "unavailable"

    /** Called with the command before it is answered; a test changes the data here to change it mid-read. */
    var beforeAnswer: (String) -> Unit = {}

    /** The channel is lost when this many requests were asked in all; null never. */
    var lostAfter: Int? = null

    /** The error the computer answers to a push, for a test of a push that is refused; null takes it. */
    var refusePush: (JsonObject) -> String? = { null }

    /** The error the computer answers to a delete, for a test of a delete that is refused; null takes it. */
    var refuseDelete: (JsonObject) -> String? = { null }

    /** The computer does what a request asks, and then the channel is lost before the phone has the answer. */
    var dropAnswer: (JsonObject) -> Boolean = { false }

    val requests = mutableListOf<JsonObject>()

    /** The reason the computer gives for every press on a suggestion; none: it does what it is asked. */
    var actError: String? = null

    /** The suggestions the computer is adding as the person's items: it says so to a press of it. */
    val adding = mutableSetOf<String>()

    /** What the run of a suggestion has done, by the id of the suggestion; the agent tells it from format 7. */
    val steps = mutableMapOf<String, FakeSteps>()

    class FakeSteps(
        val session: String,
        val entries: List<JsonObject>,
        val running: Boolean = true,
    )

    class FakeChat(
        var title: String,
        val started: String,
        var items: List<JsonObject>,
        var origin: String = "computer",
        var deletedAt: String? = null,
    )

    /** The objects of the types the computer has besides the suggestions, by the type; it has types from format 8. */
    val objects = mutableMapOf<String, List<SyncedObject>>()

    /** The requests, with a press that came as an object as the older command that asks the same. */
    val told: List<JsonObject> get() = requests.map(::asCommand)

    /** The commands that were asked; what is asked by a type is named as the older command for it. */
    fun commands(): List<String> = requests.map { asOlderCommand(it).command() }

    fun dataCommands(): List<String> = commands().filter { it != "sync-check" }

    /** The requests of one command, in the order they were asked. */
    fun asked(command: String): List<JsonObject> = requests.map(::asOlderCommand).filter { it.command() == command }

    private fun JsonObject.command() = getValue("cmd").jsonPrimitive.content

    override suspend fun <T> reach(block: (ComputerChannel) -> T): ComputerReach<T> {
        missed?.let { return ComputerReach.Missed(it) }
        return try {
            ComputerReach.Reached(block(Channel()))
        } catch (_: ComputerLost) {
            ComputerReach.Missed(ComputerLink.Unreachable)
        }
    }

    private fun factsToken() = "facts-${facts.hashCode()}"

    /** The token stands for the format too, as the agent's does: an update of the computer changes it. */
    private fun chatsToken(): String {
        val held = chats.map { (id, chat) -> id to listOf(chat.title, chat.items, chat.origin, chat.deletedAt) }
        return "chats-$format-${held.hashCode()}"
    }

    private fun dashboardToken() = "dashboard-${listOf(numbers, document, zone).hashCode()}"

    private fun suggestionsToken() = "suggestions-${suggestions.hashCode()}"

    private inner class Channel : ComputerChannel {
        override val identity: String get() = this@FakeComputer.identity

        override fun ask(request: JsonObject): JsonObject {
            if (lostAfter?.let { requests.size >= it } == true) throw ComputerLost()
            requests += request
            askedItsWay = askedItsWay && isAskedItsWay(request)
            val command = asOlderCommand(request).command()
            beforeAnswer(command)
            val reply =
                when {
                    erasing -> failure("erasing")
                    command in failing -> failure("$command $errorText")
                    else -> answer(request.command(), request)
                }
            if (dropAnswer(asCommand(request))) throw ComputerLost()
            return reply
        }
    }

    private fun answer(
        command: String,
        request: JsonObject,
    ): JsonObject =
        when (command) {
            "sync-check" -> {
                checkAnswer()
            }

            "sync-facts" -> {
                part(request, factsToken(), facts)
            }

            "sync-chats" -> {
                part(request, chatsToken(), headers())
            }

            "sync-chat" -> {
                part(request, chatsToken(), chats[request["id"]!!.jsonPrimitive.content]?.items.orEmpty())
            }

            "sync-suggestion-steps" -> {
                stepsAnswer(request)
            }

            "sync-document" -> {
                documentAnswer()
            }

            "sync-dashboard" -> {
                part(request, dashboardToken(), numbers)
            }

            "sync-suggestions" -> {
                part(request, suggestionsToken(), suggestions.orEmpty())
            }

            "sync-objects" -> {
                objectsAnswer(request)
            }

            else -> {
                take(command, request)
            }
        }

    /** The commands that give the computer something. */
    private fun take(
        command: String,
        request: JsonObject,
    ): JsonObject =
        when (command) {
            "sync-push-chat" -> {
                push(request)
            }

            "sync-delete-chat" -> {
                delete(request)
            }

            "sync-suggestion-settle", "sync-suggestion-run", "sync-suggestion-instruct", "sync-suggestion-reply" -> {
                act(command, request)
            }

            "sync-put" -> {
                when (request["type"]) {
                    JsonPrimitive(ACTION_TYPE) -> putAction(request)
                    JsonPrimitive(TURNS_TYPE), JsonPrimitive(DELETE_TYPE) -> putChat(request)
                    else -> putObject(request)
                }
            }

            else -> {
                failure("unknown command")
            }
        }

    private fun headers(): List<JsonObject> =
        chats.filterValues { format >= 3 || it.deletedAt == null }.map { (id, chat) -> header(id, chat) }

    private fun objectsAnswer(request: JsonObject): JsonObject {
        val type = request["type"]!!.jsonPrimitive.content
        val held = types()[type]
        return when {
            type in MEMORY_TYPES && typesMemory -> memoryAnswer(type, request)
            type in DASHBOARD_TYPES && typesDashboard -> dashboardAnswer(type, request)
            type == LINE_TYPE && typesChats -> linesAnswer(request["of"]!!.jsonPrimitive.content, request)
            held == null -> failure("unknown type")
            else -> part(request, tokenOf(type, held), held)
        }
    }

    /** All of the Memory has one token, whichever of its types is asked. */
    private fun memoryAnswer(
        type: String,
        request: JsonObject,
    ): JsonObject {
        val held = memoryObjects(facts).getValue(type)
        return part(request, factsToken(), held.map { objectJson(type, it.id, it.body) })
    }

    /** The page, the numbers and the Time tracker have one token too. */
    private fun dashboardAnswer(
        type: String,
        request: JsonObject,
    ): JsonObject {
        val held = dashboardObjects(numbers, document, zone).getValue(type)
        return part(request, dashboardToken(), held.map { objectJson(type, it.id, it.body) })
    }

    private fun linesAnswer(
        chat: String,
        request: JsonObject,
    ): JsonObject {
        val lines = chats[chat]?.items ?: return failure("no such chat")
        return part(request, chatsToken(), lines.mapIndexed { n, line -> objectJson(LINE_TYPE, "$chat/$n", line) })
    }

    private fun tokenOf(
        type: String,
        held: List<JsonObject>,
    ) = when (type) {
        CHAT_TYPE -> chatsToken()
        THING_TYPE -> factsToken()
        NUMBERS_TYPE -> dashboardToken()
        else -> "$type ${held.hashCode()}"
    }

    private var askedItsWay = true

    /** True when each request was asked the way the computer had it then: by types, or by a command. */
    fun wasAskedItsWay(): Boolean = askedItsWay

    private fun isAskedItsWay(request: JsonObject): Boolean =
        when {
            request.command() in CHAT_COMMANDS -> !typesChats
            request.command() == "sync-facts" -> !typesMemory
            request.command() in DASHBOARD_COMMANDS -> !typesDashboard
            request.text("type") in MEMORY_TYPES -> typesMemory
            request.text("type") in DASHBOARD_TYPES -> typesDashboard
            else -> asOlderCommand(request) === request || typesChats
        }

    /** False makes it a computer that has types, and the chats by their older commands only. */
    var chatsAsTypes = true

    /** False makes it a computer that has types, and its Memory by the older command only. */
    var memoryAsTypes = true

    /** False makes it a computer that has types, and its dashboard by the older commands only. */
    var dashboardAsTypes = true

    private val typesDashboard get() = dashboardAsTypes && format >= FORMAT_TYPES

    private val typesMemory get() = memoryAsTypes && format >= FORMAT_TYPES

    private val typesChats get() = chatsAsTypes && format >= FORMAT_TYPES

    /** The objects of every type the phone can read, none before format 8. */
    private fun types(): Map<String, List<JsonObject>> {
        if (format < FORMAT_TYPES) return emptyMap()
        val cards = suggestions?.filter { it.text("kind") == "suggestion" }?.map { it.asObject(CARD_TYPE) }
        val others = objects.mapValues { (type, held) -> held.map { objectJson(type, it.id, it.body) } }
        val headers = headers().map { it.asObject(CHAT_TYPE) }.takeIf { typesChats }
        // The check names the things only: the links and what was learned are read with them.
        val things = emptyList<JsonObject>().takeIf { typesMemory }
        // And the numbers only of the dashboard.
        val counted = emptyList<JsonObject>().takeIf { typesDashboard }
        return others +
            listOf(CARD_TYPE to cards, CHAT_TYPE to headers, THING_TYPE to things, NUMBERS_TYPE to counted)
                .mapNotNull { (type, held) -> held?.let { type to it } }
    }

    /** The turns or the delete of a chat, taken as the older command takes them and answered with the chat. */
    private fun putChat(request: JsonObject): JsonObject {
        val command = asOlderCommand(request)
        val done =
            when {
                !typesChats -> failure("unknown type")
                request.toString().encodeToByteArray().size > MAX_LINE_BYTES -> failure("invalid sync request")
                else -> take(command.command(), command)
            }
        if ("error" in done) return done
        val id = done["id"]!!.jsonPrimitive.content
        return buildJsonObject {
            put("ok", true)
            put("format", format)
            put("type", CHAT_TYPE)
            put("id", id)
            put("object", header(id, chats.getValue(id)).asObject(CHAT_TYPE).getValue("body"))
        }
    }

    /** The older command for what a request for a type of a part asks; any other as it is. */
    private fun asOlderCommand(request: JsonObject): JsonObject {
        val older =
            when ((request["type"] as? JsonPrimitive)?.content) {
                in MEMORY_TYPES -> "sync-facts"
                PAGE_TYPE -> "sync-document"
                in DASHBOARD_TYPES -> "sync-dashboard"
                CHAT_TYPE -> "sync-chats"
                LINE_TYPE -> "sync-chat"
                TURNS_TYPE -> "sync-push-chat"
                DELETE_TYPE -> "sync-delete-chat"
                else -> return request
            }
        return buildJsonObject {
            put("cmd", older)
            for ((key, value) in request) {
                if (key !in
                    setOf("cmd", "type", "body")
                ) {
                    put(if (key == "of") "id" else key, value)
                }
            }
            (request["body"] as? JsonObject)?.forEach { (key, value) -> put(key, value) }
        }
    }

    private fun JsonObject.asObject(type: String) = objectJson(type, text("id"), JsonObject(this - "id" - "kind"))

    private fun objectJson(
        type: String,
        id: String?,
        body: JsonObject,
    ) = buildJsonObject {
        put("type", type)
        id?.let { put("id", it) }
        put("body", body)
    }

    private fun putAction(request: JsonObject): JsonObject {
        val command = asCommand(request)
        val done = act(command["cmd"]!!.jsonPrimitive.content, command)
        if ("error" in done) return done
        val card = (done["suggestion"] as? JsonObject)?.asObject(CARD_TYPE)
        val now = mapOf("type" to JsonPrimitive(CARD_TYPE), "object" to (card?.get("body") ?: JsonNull))
        return JsonObject(done - "suggestion" + now)
    }

    private fun putObject(request: JsonObject): JsonObject {
        val type = request["type"]!!.jsonPrimitive.content
        val held = objects[type]
        if (actError != null || held == null) return failure(actError ?: "unknown type")
        val id = request["id"]!!.jsonPrimitive.content
        val body = request.getValue("body") as JsonObject
        objects[type] = held.filter { it.id != id } + SyncedObject(id, body)
        return buildJsonObject {
            put("ok", true)
            put("format", format)
            put("type", type)
            put("id", id)
            put("object", body)
        }
    }

    /** The older command that asks what an action on a suggestion asks; any other request as it is. */
    private fun asCommand(request: JsonObject): JsonObject {
        if (request["type"] != JsonPrimitive(ACTION_TYPE)) return asOlderCommand(request)
        val body = request.getValue("body") as JsonObject
        val act = body["act"]!!.jsonPrimitive.content
        return buildJsonObject {
            put("cmd", "sync-suggestion-" + if (act == "close" || act == "dismiss") "settle" else act)
            put("id", body.getValue("suggestion"))
            when (act) {
                "close" -> put("state", "closed")
                "dismiss" -> put("state", "dismissed")
                "run" -> put("option", body.getValue("option"))
                "instruct" -> put("instruction", body.getValue("words"))
                "reply" -> put("reply", body.getValue("words"))
            }
            if (act != "close" && act != "dismiss") put("press", request.getValue("id"))
        }
    }

    private fun failure(text: String): JsonObject = buildJsonObject { put("error", text) }

    private fun checkAnswer(): JsonObject =
        buildJsonObject {
            put("ok", true)
            put("format", format)
            put(
                "tokens",
                buildJsonObject {
                    put("facts", factsToken())
                    put("chats", chatsToken())
                    put("dashboard", dashboardToken())
                    if (suggestions != null) put("suggestions", suggestionsToken())
                },
            )
            reset?.let { put("reset", it) }
            if (format >= FORMAT_TYPES) {
                val tokens = types().mapValues { (type, held) -> JsonPrimitive(tokenOf(type, held)) }
                put("types", JsonObject(tokens))
            }
        }

    private fun header(
        id: String,
        chat: FakeChat,
    ) = buildJsonObject {
        put("kind", "chat")
        put("id", id)
        put("title", chat.title)
        put("started", chat.started)
        put("origin", chat.origin)
        put("count", chat.items.size)
        chat.deletedAt?.let {
            put("deleted", true)
            put("deleted_at", it)
        }
    }

    private fun taken(
        id: String,
        added: Int,
        forked: Boolean = false,
        deleted: Boolean = false,
    ): JsonObject =
        buildJsonObject {
            put("ok", true)
            put("format", format)
            put("id", id)
            put("forked", forked)
            put("added", added)
            if (deleted) put("deleted", true)
        }

    /** What the agent does with the phone's turns; see the module of the agent for the rules. */
    private fun push(request: JsonObject): JsonObject {
        val refusal = if (format < 2) "unknown command" else refusePush(request) ?: invalidPush(request)
        return if (refusal == null) pushTurns(request) else failure(refusal)
    }

    private fun turnsOf(request: JsonObject): List<JsonObject> =
        (request["turns"] as? JsonArray)?.filterIsInstance<JsonObject>().orEmpty()

    /** The error for a push that does not hold one to 200 different turns with text, or that is over the line. */
    private fun invalidPush(request: JsonObject): String? {
        val turns = turnsOf(request)
        val keys = turns.map { Triple(it["time"], it["role"], it["text"]) }
        val fits =
            turns.size in 1..MAX_PUSH_TURNS &&
                request.toString().encodeToByteArray().size <= MAX_LINE_BYTES &&
                keys.toSet().size == keys.size &&
                turns.all { hasText(it) }
        return "invalid sync request".takeUnless { fits }
    }

    private fun hasText(turn: JsonObject): Boolean = (turn["text"] as? JsonPrimitive)?.content.orEmpty().isNotEmpty()

    private fun pushTurns(request: JsonObject): JsonObject {
        val id = request["id"]!!.jsonPrimitive.content
        val seen = (request["seen"] as? JsonPrimitive)?.takeUnless { it is JsonNull }?.content
        val items =
            turnsOf(request).map {
                message(
                    it["role"]!!.jsonPrimitive.content,
                    it["text"]!!.jsonPrimitive.content,
                    it["time"]!!.jsonPrimitive.content,
                )
            }
        val chat = chats[id]
        return when {
            chat == null -> startChat(id, seen, items)
            chat.deletedAt != null -> taken(id, 0, deleted = true)
            else -> continueChat(id, chat, seen, items)
        }
    }

    /** A chat the computer does not hold is made from the turns, and has no place to follow. */
    private fun startChat(
        id: String,
        seen: String?,
        items: List<JsonObject>,
    ): JsonObject {
        if (seen != null) return failure("unknown seen")
        val first = items.first()
        val title = first["text"]!!.jsonPrimitive.content.take(TITLE_LENGTH)
        chats[id] = FakeChat(title, first["time"]!!.jsonPrimitive.content, items, origin = "phone")
        return taken(id, items.size)
    }

    private fun continueChat(
        id: String,
        chat: FakeChat,
        seen: String?,
        items: List<JsonObject>,
    ): JsonObject {
        val at = if (seen == null) 0 else chat.items.indexOfLast { it["time"]?.jsonPrimitive?.content == seen } + 1
        return when {
            seen != null && at == 0 -> {
                failure("unknown seen")
            }

            chat.items.drop(at).take(items.size) == items -> {
                taken(id, 0)
            }

            at == chat.items.size -> {
                chat.items += items
                taken(id, items.size)
            }

            else -> {
                fork(id, chat, at, items)
            }
        }
    }

    /** The computer holds lines after the place the phone continues from: the phone's turns go to a fork. */
    private fun fork(
        id: String,
        chat: FakeChat,
        at: Int,
        items: List<JsonObject>,
    ): JsonObject {
        val fork = "$id~fork~${items.first()["time"]!!.jsonPrimitive.content}"
        val held = chats[fork]
        return when {
            held == null -> {
                chats[fork] = FakeChat(chat.title, chat.started, chat.items.take(at) + items, origin = "continued")
                taken(fork, items.size, forked = true)
            }

            held.deletedAt != null -> {
                taken(fork, 0, forked = true, deleted = true)
            }

            else -> {
                taken(fork, 0, forked = true)
            }
        }
    }

    /** A delete of the phone: the chat is marked and keeps nothing; a chat the computer lacks is marked as well. */
    private fun delete(request: JsonObject): JsonObject {
        val refused = if (format < 3) "unknown command" else refuseDelete(request)
        if (refused != null) return failure(refused)
        val id = request["id"]!!.jsonPrimitive.content
        val time = request["time"]!!.jsonPrimitive.content
        val chat = chats[id]
        when {
            chat == null -> {
                chats[id] = FakeChat("", time, emptyList(), origin = "phone", deletedAt = time)
            }

            chat.deletedAt == null -> {
                chat.deletedAt = time
                chat.title = ""
                chat.items = emptyList()
            }
        }
        return buildJsonObject {
            put("ok", true)
            put("format", format)
            put("id", id)
            put("deleted", true)
        }
    }

    /** A close, a dismiss or a run of a suggestion, done to the list the computer gives. */
    @Suppress("ReturnCount")
    private fun act(
        command: String,
        request: JsonObject,
    ): JsonObject {
        if (format < 4) return failure("unknown command")
        actError?.let { return failure(it) }
        val id = request["id"]!!.jsonPrimitive.content
        if (id in adding && request["option"]?.jsonPrimitive?.content == "add_item") return failure("adding")
        val list = suggestions.orEmpty()
        val item =
            list.firstOrNull {
                it["id"]?.jsonPrimitive?.content == id &&
                    it["state"]?.jsonPrimitive?.content == "open"
            }
        if (item == null) return failure("no open suggestion")
        suggestions =
            when {
                command != "sync-suggestion-settle" -> {
                    list.map {
                        if (it === item) {
                            JsonObject(
                                it + (
                                    "run" to
                                        buildJsonObject {
                                            put("status", "running")
                                            put("option", "do_it")
                                        }
                                ),
                            )
                        } else {
                            it
                        }
                    }
                }

                request["state"]!!.jsonPrimitive.content == "dismissed" -> {
                    list - item
                }

                else -> {
                    list.map { if (it === item) JsonObject(it + ("state" to JsonPrimitive("closed"))) else it }
                }
            }
        return buildJsonObject {
            put("ok", true)
            put("format", format)
            put("id", id)
            put("suggestion", suggestions.orEmpty().firstOrNull { it["id"]?.jsonPrimitive?.content == id } ?: JsonNull)
        }
    }

    /** The steps after the one the phone has, [pageSize] to an answer. */
    private fun stepsAnswer(request: JsonObject): JsonObject {
        val told = steps[request["id"]!!.jsonPrimitive.content]?.takeIf { format >= 7 }
        val left = told?.entries.orEmpty().filter { (it.number("seq") ?: 0) > request["after"]!!.jsonPrimitive.int }
        val page = left.take(pageSize)
        return if (told == null) {
            failure("no open suggestion")
        } else {
            buildJsonObject {
                put("ok", true)
                put("format", format)
                put("id", request["id"]!!)
                put("running", told.running)
                put("session", told.session)
                put("last", page.lastOrNull()?.number("seq") ?: told.entries.size)
                put("more", left.size > page.size)
                put("entries", JsonArray(page))
            }
        }
    }

    private fun documentAnswer(): JsonObject =
        buildJsonObject {
            put("ok", true)
            put("format", format)
            put("token", dashboardToken())
            put("document", document ?: JsonNull)
            put("zone", zone)
        }

    private fun part(
        request: JsonObject,
        token: String,
        items: List<JsonObject>,
    ): JsonObject {
        val asked = (request["token"] as? JsonPrimitive)?.content
        if (asked != null && asked != token) {
            return buildJsonObject {
                put("ok", true)
                put("changed", true)
                put("token", token)
                put("items", JsonArray(emptyList()))
                put("next", JsonNull)
            }
        }
        val after = (request["after"] as? JsonPrimitive)?.int ?: 0
        val page = items.drop(after).take(pageSize)
        val next = (after + page.size).takeIf { it < items.size }
        return buildJsonObject {
            put("ok", true)
            put("format", format)
            put("token", token)
            put("items", JsonArray(page))
            put("next", next?.let { JsonPrimitive(it) } ?: JsonNull)
        }
    }
}

private const val MAX_PUSH_TURNS = 200
private val CHAT_COMMANDS = setOf("sync-chats", "sync-chat", "sync-push-chat", "sync-delete-chat")
private val DASHBOARD_COMMANDS = setOf("sync-dashboard", "sync-document")
private const val MAX_LINE_BYTES = 16 * 1024
internal const val TITLE_LENGTH = 40

/** A `thing` item of the linked profile. */
fun fact(
    id: String,
    value: JsonElement = JsonPrimitive("value of $id"),
    kind: String = "project",
) = buildJsonObject {
    put("kind", "thing")
    put("id", id)
    put("entity_kind", kind)
    put("property", kind)
    put("value", value)
    put("time", "2026-11-01T10:00:00Z")
}

/** A `fact` item as a computer before the linked profile sent it: the phone no longer keeps these. */
fun oldFact(id: String) =
    buildJsonObject {
        put("kind", "fact")
        put("id", id)
        put("entity_kind", "skill")
        put("property", "skills")
        put("value", "Rust")
        put("time", "2026-11-01T10:00:00Z")
    }

fun link(
    from: String,
    to: String,
) = buildJsonObject {
    put("kind", "link")
    put("from", from)
    put("link", "works_on")
    put("to", to)
    put("fields", buildJsonObject { })
}

fun learned(
    id: String,
    tool: String,
    count: Int,
) = buildJsonObject {
    put("kind", "learned")
    put("id", id)
    put("tool", tool)
    put("count", count)
}

fun message(
    role: String,
    text: String,
    time: String = "2026-11-01T10:00:00Z",
) = buildJsonObject {
    put("kind", "message")
    put("role", role)
    put("time", time)
    put("text", text)
}

fun toolLine(
    line: String,
    time: String = "2026-11-01T10:00:00Z",
) = buildJsonObject {
    put("kind", "tool")
    put("time", time)
    put("line", line)
}

fun numbersItem(
    widget: String,
    day: String,
    minutes: Int,
) = buildJsonObject {
    put("kind", "numbers")
    put("period", "day")
    put("widget", widget)
    put(
        "input",
        buildJsonObject {
            put("widget", widget)
            put(
                "days",
                JsonArray(
                    listOf(
                        buildJsonObject {
                            put("label", day)
                            put("start", "${day}T00:00:00Z")
                            put("end", "${day}T23:59:00Z")
                        },
                    ),
                ),
            )
        },
    )
    put(
        "answer",
        buildJsonObject {
            // The computer counts minutes as decimals.
            put("total_minutes", minutes.toDouble())
            put("session_count", 1)
            put("hidden_project_count", 0)
            put("groups", JsonArray(emptyList()))
            put(
                "days",
                JsonArray(
                    listOf(
                        buildJsonObject {
                            put("label", day)
                            put("minutes", minutes.toDouble())
                        },
                    ),
                ),
            )
        },
    )
}

/** One task of the Time tracker as the computer sends it: the minutes are decimals. */
fun trackerTask(
    name: String,
    minutes: Double,
    activity: String = "Development",
) = buildJsonObject {
    put("name", name)
    put("product", "Atlas")
    put("activity", activity)
    put("ticket", "No ticket")
    put("project", "atlas")
    put("minutes", minutes)
    put("session_count", 1)
}

/** The Time tracker over a day or a week (`period` is `day` or `week`), with the days given as label and minutes. */
fun trackerItem(
    period: String,
    start: String,
    days: List<Pair<String, Double>>,
    tasks: List<JsonObject>,
) = buildJsonObject {
    put("kind", "tracker")
    put("period", period)
    put("start", start)
    put(
        "answer",
        buildJsonObject {
            put("total_minutes", days.sumOf { it.second })
            put("session_count", tasks.size)
            put(
                "days",
                JsonArray(
                    days.map { (label, minutes) ->
                        buildJsonObject {
                            put("label", label)
                            put("minutes", minutes)
                        }
                    },
                ),
            )
            put("tasks", JsonArray(tasks))
        },
    )
}
