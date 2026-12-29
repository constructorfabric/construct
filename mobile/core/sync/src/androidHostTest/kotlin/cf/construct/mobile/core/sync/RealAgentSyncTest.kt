package cf.construct.mobile.core.sync

import app.cash.sqldelight.db.QueryResult
import cf.construct.mobile.core.connection.ComputerAccess
import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.connection.ComputerLink
import cf.construct.mobile.core.connection.ComputerReach
import cf.construct.mobile.core.connection.PairResult
import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.ConversationOrigin
import cf.construct.mobile.core.model.DashboardInput
import cf.construct.mobile.core.model.DashboardNumbers
import cf.construct.mobile.core.model.RunStatus
import cf.construct.mobile.core.model.SuggestionAct
import cf.construct.mobile.core.model.TrackerSpan
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import org.junit.After
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

private const val INSERT_PHONE_CHAT =
    "INSERT INTO conversation(id, title, time, origin) " +
        "VALUES ('phone', 'Mine', '2026-11-04T10:00:00Z', 'phone')"

/** Two pings of the watch, and a margin: the phone reads the computer's revocation at its next ping. */
private const val WATCH_TIMEOUT = 15_000L

/**
 * The sync against the agent's own test program, a real process that speaks the real protocol over real TLS: what the
 * phone's engine reads is what the agent serves.
 */
class RealAgentSyncTest : RealAgentTest() {
    /** Every answer of the numbers the copy holds, with the input it was counted for. */
    private fun storedNumbers(): List<Pair<DashboardInput, DashboardNumbers>> =
        driver
            .executeQuery(
                null,
                "SELECT input_json, numbers_json FROM numbers",
                { cursor ->
                    val rows = mutableListOf<Pair<DashboardInput, DashboardNumbers>>()
                    while (cursor.next().value) {
                        rows +=
                            Json.decodeFromString(DashboardInput.serializer(), cursor.getString(0)!!) to
                            Json.decodeFromString(DashboardNumbers.serializer(), cursor.getString(1)!!)
                    }
                    QueryResult.Value(rows)
                },
                0,
            ).value

    private fun someData(name: String) =
        data(name).apply {
            facts = listOf(MadeUpData.fact("f1"), MadeUpData.fact("f2", buildJsonObject { put("name", "Rust") }))
            chats =
                listOf(
                    MadeUpData.chat(
                        "c1",
                        "Plan",
                        buildJsonObject {
                            put("kind", "message")
                            put("role", "user")
                            put("time", "2026-11-01T10:00:00Z")
                            put("text", "Plan my week")
                        },
                        buildJsonObject {
                            put("kind", "tool")
                            put("time", "2026-11-01T10:00:01Z")
                            put("line", "Looked up your profile")
                        },
                        buildJsonObject {
                            put("kind", "message")
                            put("role", "assistant")
                            put("time", "2026-11-01T10:00:02Z")
                            put("text", "Start on Monday.")
                        },
                    ),
                )
            sessions =
                listOf(
                    MadeUpData.session("app", "2026-11-02T10:00:00Z", "2026-11-02T10:01:00Z", "2026-11-02T10:02:00Z"),
                )
            write()
        }

    @Test
    fun theFirstCopyGivesTheFactsTheChatsAndTheNumbersTheAgentServes() {
        val agent = start("a", someData("a"))
        assertEquals(PairResult.Paired, pair(agent))
        val progress = mutableListOf<StepProgress>()

        assertEquals(SyncResult.Done, runBlocking { engine.sync { progress += it } })

        assertEquals(listOf("f1", "f2"), copy.facts().facts.map { it.factId })
        assertEquals(
            listOf(ChatRole.USER, ChatRole.TOOL, ChatRole.ASSISTANT),
            copy.messages("c1")?.map { it.role },
        )
        assertEquals("Looked up your profile", copy.messages("c1")?.get(1)?.text)
        assertEquals(ConversationOrigin.COMPUTER, copy.conversations().single().origin)
        val document = copy.document().document
        assertNotNull(document, "the agent's default dashboard: the Time tracker")
        assertEquals("Time tracker", document.title)
        // The widgets of the Time tracker are drawn from its own items below, so the phone's document holds none.
        assertEquals(emptyList(), document.widgets.map { it.id })
        assertTrue(storedNumbers().none { (input, _) -> input is DashboardInput.ForWidget })
        // The Time tracker as the program counts it: the same three minutes, in one task of the project.
        val day = copy.timeTracker(TrackerSpan.DAY, "2026-11-02")
        assertNotNull(day)
        assertEquals(3, day.totalMinutes)
        assertEquals(listOf("app"), day.tasks.map { it.project })
        assertEquals(3, day.tasks.sumOf { it.minutes })
        assertEquals(7, copy.timeTracker(TrackerSpan.WEEK, "2026-11-02")?.days?.size)
        assertNull(copy.timeTracker(TrackerSpan.DAY, "2026-11-03"))
        assertEquals("UTC", copy.syncRecord().zone)
        assertTrue(copy.syncRecord().firstCopyDone)
        assertEquals(listOf(SyncStep.MEMORY, SyncStep.CHATS, SyncStep.DASHBOARD), progress.map { it.step }.distinct())
        assertTrue(progress.all { it.copied >= 0 })
    }

    @Test
    fun aCheckThatFindsNothingNewAsksForNoData() {
        val agent = start("a", someData("a"))
        pair(agent)
        sync()
        asked.clear()

        assertEquals(SyncResult.Done, sync())

        assertEquals(listOf("sync-check"), asked)
    }

    @Test
    fun aNewFactAChatAndAMessageComeAndADeletedFactAndChatGo() {
        val data = someData("a")
        val agent = start("a", data)
        pair(agent)
        sync()

        data.facts = listOf(MadeUpData.fact("f2", buildJsonObject { put("name", "Rust") }), MadeUpData.fact("f3"))
        val first = data.chats.single()
        val more =
            buildJsonObject {
                put("kind", "message")
                put("role", "user")
                put("time", "2026-11-02T09:00:00Z")
                put("text", "And Tuesday?")
            }
        val grown = (first["items"] as JsonArray).map { it as JsonObject } + more
        data.chats = listOf(MadeUpData.chatOf("c1", "Plan", grown), MadeUpData.chat("c2", "New chat", more))
        data.write()
        asked.clear()
        assertEquals(SyncResult.Done, sync())

        assertEquals(listOf("f2", "f3"), copy.facts().facts.map { it.factId })
        assertEquals(4, copy.messages("c1")?.size)
        assertEquals("And Tuesday?", copy.messages("c2")?.single()?.text)
        assertFalse("sync-dashboard" in asked, "the numbers did not change")

        data.chats = listOf(MadeUpData.chat("c2", "New chat", more))
        data.write()
        sync()
        assertNull(copy.messages("c1"))
    }

    @Test
    fun theComputerErasingEverythingEmptiesThePhoneEvenTheChatsItStartedAndWhatItStartsAfterStays() {
        val data = someData("a")
        val agent = start("a", data)
        pair(agent)
        sync()
        driver.execute(null, INSERT_PHONE_CHAT, 0)
        driver.execute(null, "INSERT INTO message VALUES ('phone', 0, 'USER', 'Mine', '2026-11-04T10:00:00Z')", 0)

        data.facts = emptyList()
        data.chats = emptyList()
        data.sessions = emptyList()
        data.write()
        assertEquals("erased", agent.control("erase"))
        assertEquals(SyncResult.Done, sync())

        assertEquals(0, copy.facts().facts.size)
        assertEquals(emptyList(), copy.conversations())
        assertEquals(emptyList(), storedNumbers())

        driver.execute(
            null,
            "INSERT INTO conversation(id, title, time, origin) " +
                "VALUES ('phone2', 'After', '2026-11-05T10:00:00Z', 'phone')",
            0,
        )
        sync()
        assertEquals(listOf("phone2"), copy.conversations().map { it.id })
    }

    @Test
    fun aSyncThatIsCutByTheProgramStoppingLeavesTheCopyAsItWasAndTheNextOneCompletes() {
        val dir = folder.newFolder("a")
        val port = RealAgent.freePort()
        val data = someData("a")
        val agent = start("a", data, port, dir)
        pair(agent)
        sync()
        val before = copy.facts().facts

        data.facts += MadeUpData.fact("f9")
        data.write()
        // The program is stopped after the check has been answered, as a computer that goes to sleep in the middle.
        val cut = SyncEngine(stoppingAfter(phone, agent, "sync-check"), copy)
        assertEquals(SyncResult.Missed(ComputerLink.Unreachable), runBlocking { cut.sync() })
        assertEquals(before, copy.facts().facts)

        val again = start("a2", data, port, dir)
        // The same computer on the same address and port: the phone connects with what it holds.
        assertEquals(SyncResult.Done, sync())
        assertEquals(3, copy.facts().facts.size)
        assertNotNull(again)
    }

    private fun stoppingAfter(
        inner: ComputerAccess,
        agent: RealAgent,
        command: String,
    ) = object : ComputerAccess {
        override suspend fun <T> reach(block: (ComputerChannel) -> T): ComputerReach<T> =
            inner.reach { channel ->
                block(
                    object : ComputerChannel by channel {
                        override fun ask(request: JsonObject): JsonObject {
                            val answer = channel.ask(request)
                            if (request["cmd"] == JsonPrimitive(command)) agent.stop()
                            return answer
                        }
                    },
                )
            }
    }

    @Test
    fun theSameComputerOnANewPortKeepsTheCopyAndAnotherComputerEmptiesIt() {
        val dirA = folder.newFolder("a")
        val a = someData("a")
        val first = start("a", a, dir = dirA)
        assertEquals(PairResult.Paired, pair(first))
        sync()
        driver.execute(null, INSERT_PHONE_CHAT, 0)
        first.stop()

        // The same computer, restarted on another port: pairing again keeps the copy, and shows no loading screen.
        val moved = start("a-moved", a, dir = dirA)
        assertEquals(PairResult.Paired, pair(moved))
        assertEquals(listOf("f1", "f2"), copy.facts().facts.map { it.factId })
        assertTrue(copy.syncRecord().firstCopyDone)
        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("sync-check"), asked)

        // Another computer: from the moment the pairing completes, nothing of the old one is there.
        val b =
            data("b").apply {
                facts = listOf(MadeUpData.fact("b1"))
                write()
            }
        val other = start("b", b)
        assertEquals(PairResult.Paired, pair(other))
        assertEquals(0, copy.facts().facts.size)
        assertEquals(listOf("phone"), copy.conversations().map { it.id })
        assertNull(copy.document().document)
        assertEquals(emptyList(), storedNumbers())
        assertFalse(copy.syncRecord().firstCopyDone)
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("b1"), copy.facts().facts.map { it.factId })
        assertEquals(listOf("phone"), copy.conversations().map { it.id })

        // And the other way round: the first computer again.
        val back = start("a-again", a, dir = dirA)
        assertEquals(PairResult.Paired, pair(back))
        assertEquals(0, copy.facts().facts.size)
        sync()
        assertEquals(listOf("f1", "f2"), copy.facts().facts.map { it.factId })
    }

    @Test
    fun aPhoneThatPairsAgainAfterTheComputerUnpairedItKeepsTheChatsItStarted() {
        val dir = folder.newFolder("a")
        val data = someData("a")
        val first = start("a", data, dir = dir)
        pair(first)
        sync()
        val marker = copy.syncRecord().resetMarker
        assertNotNull(marker)
        driver.execute(null, INSERT_PHONE_CHAT, 0)
        driver.execute(null, "INSERT INTO message VALUES ('phone', 0, 'USER', 'Mine', '2026-11-04T10:00:00Z')", 0)
        assertEquals("unpaired", first.control("unpair"))
        first.stop()

        // The computer drops its marker with its last phone and makes a new one for the next pairing.
        val again = start("a-again", data, dir = dir)
        assertEquals(PairResult.Paired, pair(again))
        assertEquals(SyncResult.Done, sync())

        assertNotEquals(marker, copy.syncRecord().resetMarker, "the computer made a new marker for the new pairing")
        assertEquals(listOf("c1", "phone"), copy.conversations().map { it.id }.sorted())
        assertEquals(listOf("f1", "f2"), copy.facts().facts.map { it.factId })
    }

    @Test
    fun aPhoneThatTheComputerUnpairedWhileItWasAwayLearnsItWhenItWatchesAgain() {
        val agent = start("a", someData("a"))
        pair(agent)
        sync()
        assertEquals("unpaired", agent.control("unpair"))

        // A sync alone takes nothing away; the app's watch of the computer does.
        assertEquals(SyncResult.Missed(ComputerLink.Unreachable), sync())
        assertEquals(2, copy.facts().facts.size)

        val link = MutableStateFlow<ComputerLink?>(null)
        runBlocking {
            val watch = launch { phone.monitor { link.value = it.link } }
            withTimeout(WATCH_TIMEOUT) { link.first { it == ComputerLink.NotPaired } }
            watch.cancelAndJoin()
        }

        assertEquals(emptyList(), copy.facts().facts)
        assertEquals(emptyList(), copy.conversations())
    }

    @Test
    fun aPhoneThatTheComputerUnpairsWhileItWatchesRemovesTheComputersCopyAndKeepsItsOwnChats() {
        val agent = start("a", someData("a"))
        pair(agent)
        assertEquals(SyncResult.Done, sync())
        driver.execute(null, INSERT_PHONE_CHAT, 0)
        assertNotNull(copy.timeTracker(TrackerSpan.DAY, "2026-11-02"))

        val link = MutableStateFlow<ComputerLink?>(null)
        runBlocking {
            val watch = launch { phone.monitor { link.value = it.link } }
            withTimeout(WATCH_TIMEOUT) { link.first { it == ComputerLink.Connected } }
            assertEquals("unpaired", agent.control("unpair"))
            withTimeout(WATCH_TIMEOUT) { link.first { it == ComputerLink.NotPaired } }
            watch.cancelAndJoin()
        }

        assertEquals(emptyList(), copy.facts().facts)
        assertEquals(listOf("phone"), copy.conversations().map { it.id })
        assertNull(copy.timeTracker(TrackerSpan.DAY, "2026-11-02"))
        assertNull(copy.document().document)
        assertNull(copy.syncRecord().computer)
    }

    @Test
    fun aKindOfItemThePhoneDoesNotKnowIsOnePlainLineAndTheSyncCompletes() {
        val data = someData("a")
        data.chats =
            listOf(
                MadeUpData.chat(
                    "c1",
                    "Odd",
                    buildJsonObject {
                        put("kind", "message")
                        put("role", "user")
                        put("time", "2026-11-01T10:00:00Z")
                        put("text", "Look")
                    },
                    buildJsonObject {
                        put("kind", "image")
                        put("time", "2026-11-01T10:00:01Z")
                        put("url", "x")
                    },
                ),
            )
        data.write()
        val agent = start("a", data)
        pair(agent)

        assertEquals(SyncResult.Done, sync())

        assertEquals(listOf("Look", UNKNOWN_ITEM_LINE), copy.messages("c1")?.map { it.text })
    }

    @Test
    fun aTypeThatOnlyTheTestKnowsGoesBothWaysWithTheRealComputer() {
        val data = data("a").apply { notes = noteTexts("n1" to "Buy milk") }.write()
        val notes = Notes(copy)
        engine = SyncEngine(counting(phone), copy, types = listOf(notes), sources = listOf(notes))
        pair(start("a", data))
        assertEquals(SyncResult.Done, sync())
        assertEquals(mapOf("n1" to "Buy milk"), notes.held)

        notes.waiting["n2"] = "Call Anna"
        assertEquals(SyncResult.Done, sync())

        // The computer has what the phone wrote, and the phone reads both back.
        val written = Json.parseToJsonElement(data.file.readText()).jsonObject["notes"]
        assertEquals(noteTexts("n1" to "Buy milk", "n2" to "Call Anna"), written)
        assertEquals(mapOf("n1" to "Buy milk", "n2" to "Call Anna"), notes.held)
        assertTrue(notes.waiting.isEmpty())
        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("sync-check"), asked)
    }

    @Test
    fun aPressGoesToTheRealComputerOnceAndTheCardComesBack() {
        val card =
            Json.parseToJsonElement(
                """{"kind":"suggestion","id":"s1","ask":"request","from":"Anna","what":"Fix the export",""" +
                    """"state":"open","choices":[{"id":"do_it","label":"Do it","does":"Fixes it."}]}""",
            )
        val data = data("a").apply { suggestions = listOf(card.jsonObject) }.write()
        pair(start("a", data))
        assertEquals(SyncResult.Done, sync())
        assertEquals("Fix the export", copy.suggestions().single().what)

        copy.requestSuggestionAct("s1", SuggestionAct(ActKind.RUN, "do_it"), "t1", press = "p1")
        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("sync-check", "sync-put", "sync-check", "sync-objects"), asked)
        val run = copy.suggestions().single().run
        assertEquals(RunStatus.RUNNING, run?.status)
        assertTrue(copy.suggestionActs().isEmpty())

        copy.requestSuggestionAct("s1", SuggestionAct(ActKind.DISMISS), "t2")
        assertEquals(SyncResult.Done, sync())
        assertTrue(copy.suggestions().isEmpty())
        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("sync-check"), asked)
    }

    private fun noteTexts(vararg notes: Pair<String, String>) =
        JsonObject(notes.associate { (id, text) -> id to JsonPrimitive(text) })

    /** A chat of the computer that has a real chat id, so that the agent takes the phone's turns into it. */

    @Test
    fun aPhoneThatIsTooOldForTheComputerIsAskedToUpdate() {
        val agent = start("a", someData("a"))
        assertEquals(PairResult.Paired, pair(agent))

        val old = SyncEngine(connection(version = 0), copy)

        assertEquals(SyncResult.Missed(ComputerLink.PhoneUpdate), runBlocking { old.sync() })
        assertEquals(SyncResult.Done, sync())
    }
}
