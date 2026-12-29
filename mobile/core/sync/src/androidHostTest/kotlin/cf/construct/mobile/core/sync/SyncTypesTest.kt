package cf.construct.mobile.core.sync

import app.cash.sqldelight.driver.jdbc.sqlite.JdbcSqliteDriver
import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.FORMAT_TYPES
import cf.construct.mobile.core.database.sql.ConstructDatabase
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

internal const val NOTE_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.test.note.v1~"

private fun note(
    id: String,
    text: String,
) = SyncedObject(id, JsonObject(mapOf("text" to JsonPrimitive(text))))

/** Notes: a type made up for the tests. Everything the sync needs to know of it is here. */
internal class Notes(
    private val copy: CopyStore,
) : SyncType,
    SyncSource {
    override val id = NOTE_TYPE
    var held = mapOf<String, String>()
    val waiting = linkedMapOf<String, String>()
    val refused = mutableMapOf<String, String>()
    val answers = mutableListOf<PutAnswer>()

    override fun keptToken(): String? = copy.typeToken(id)

    override fun read(objects: List<SyncedObject>): () -> Unit {
        val read = objects.mapNotNull { one -> one.body.text("text")?.let { one.id to it } }.toMap()
        return { held = read }
    }

    override fun waiting(): List<SyncedObject> = waiting.map { (id, text) -> note(id, text) }

    override fun answered(
        sent: SyncedObject,
        answer: PutAnswer,
    ): Boolean {
        answers += answer
        if (answer is PutAnswer.Failed) {
            if (answer.reason == "later") return false
            refused[sent.id] = answer.reason
        }
        waiting -= sent.id
        return true
    }
}

/** The core of the sync with a type it was not made for. */
class SyncTypesTest {
    private val driver = JdbcSqliteDriver(JdbcSqliteDriver.IN_MEMORY).also { ConstructDatabase.Schema.create(it) }
    private val copy = CopyStore(driver)
    private val computer = FakeComputer().also { it.format = FORMAT_TYPES }
    private val notes = Notes(copy)
    private val engine = SyncEngine(computer, copy, types = listOf(notes), sources = listOf(notes))

    private suspend fun synced() = assertEquals(SyncResult.Done, engine.sync())

    @Test
    fun theObjectsOfATypeAreReadInPagesAndOnlyWhenTheyChanged() =
        runTest {
            computer.objects[NOTE_TYPE] = listOf(note("a", "one"), note("b", "two"), note("c", "three"))
            synced()
            assertEquals(mapOf("a" to "one", "b" to "two", "c" to "three"), notes.held)
            assertEquals(2, computer.asked("sync-objects").size)

            computer.requests.clear()
            synced()
            assertEquals(listOf("sync-check"), computer.commands())
        }

    @Test
    fun aTypeThePhoneDoesNotKnowIsNotAskedFor() =
        runTest {
            computer.objects["$NOTE_TYPE.newer"] = listOf(note("a", "one"))
            synced()
            assertEquals(0, computer.asked("sync-objects").size)
        }

    @Test
    fun whatThePhoneHasGoesOnceAndComesBackWithTheRest() =
        runTest {
            computer.objects[NOTE_TYPE] = listOf(note("a", "one"))
            notes.waiting["b"] = "two"
            synced()
            assertEquals(mapOf("a" to "one", "b" to "two"), notes.held)
            assertTrue(notes.waiting.isEmpty())
            synced()
            assertEquals(1, computer.asked("sync-put").size)
        }

    @Test
    fun anObjectThatIsRefusedHoldsBackNoOtherAndOneThatMustWaitStopsTheRest() =
        runTest {
            computer.objects[NOTE_TYPE] = emptyList()
            notes.waiting += mapOf("a" to "one", "b" to "two")
            computer.actError = "later"
            synced()
            assertEquals(1, computer.asked("sync-put").size)
            assertEquals(2, notes.waiting.size)

            computer.actError = "no"
            synced()
            assertEquals(mapOf("a" to "no", "b" to "no"), notes.refused)
        }

    @Test
    fun aTypeThatChangesWhileItIsReadIsReadAgain() =
        runTest {
            computer.objects[NOTE_TYPE] = listOf(note("a", "one"), note("b", "two"), note("c", "three"))
            var reads = 0
            computer.beforeAnswer = { command ->
                if (command == "sync-objects" && ++reads == 2) computer.objects[NOTE_TYPE] = listOf(note("d", "four"))
            }
            synced()
            assertEquals(mapOf("d" to "four"), notes.held)
        }

    @Test
    fun aTypeThatCannotBeReadNowStaysAsItIsAndTheOthersGoOn() =
        runTest {
            computer.objects[NOTE_TYPE] = listOf(note("a", "one"))
            synced()
            computer.objects.clear()
            computer.facts = listOf(fact("f1"))
            synced()
            assertEquals(mapOf("a" to "one"), notes.held)
            assertEquals(listOf("f1"), copy.facts().facts.map { it.factId })
        }

    @Test
    fun anOlderComputerIsNotAskedForATypeAndSentNone() =
        runTest {
            computer.format = FORMAT_TYPES - 1
            notes.waiting["b"] = "two"
            synced()
            assertEquals(0, computer.commands().count { it == "sync-objects" || it == "sync-put" })
            assertEquals(1, notes.waiting.size)
        }

    @Test
    fun aSyncThatIsLostWritesNothingOfAType() =
        runTest {
            computer.objects[NOTE_TYPE] = listOf(note("a", "one"), note("b", "two"), note("c", "three"))
            computer.beforeAnswer = { if (it == "sync-objects") computer.lostAfter = computer.requests.size }
            assertTrue(engine.sync() is SyncResult.Missed)
            assertEquals(emptyMap(), notes.held)
            assertNull(copy.typeToken(NOTE_TYPE))
        }

    @Test
    fun aComputerThatErasedEverythingIsReadAgainWhole() =
        runTest {
            computer.objects[NOTE_TYPE] = listOf(note("a", "one"))
            synced()
            computer.reset = "marker-2"
            synced()
            assertEquals(2, computer.asked("sync-objects").size)
        }

    @Test
    fun onlyAnObjectTheComputerSaysIsGoneIsGone() {
        val base = """"ok":true,"format":8,"type":"$NOTE_TYPE","id":"a""""
        val replies =
            mapOf(
                """{$base,"object":{"text":"one"}}""" to PutAnswer.Taken(NOTE_TYPE, note("a", "one")),
                """{$base,"object":null}""" to PutAnswer.Taken(NOTE_TYPE, null),
                "{$base}" to PutAnswer.Unread,
                """{$base,"object":"one"}""" to PutAnswer.Unread,
                """{"ok":true,"type":"$NOTE_TYPE","object":{"text":"one"}}""" to PutAnswer.Unread,
                """{"ok":true,"id":"a","object":null}""" to PutAnswer.Unread,
            )
        for ((reply, meaning) in replies) {
            val channel =
                object : ComputerChannel {
                    override val identity = "A"

                    override fun ask(request: JsonObject) = Json.parseToJsonElement(reply).jsonObject
                }
            notes.waiting["a"] = "one"
            assertTrue(channel.sendObjects(listOf(notes), FORMAT_TYPES))
            assertEquals(meaning, notes.answers.last(), reply)
        }
    }

    @Test
    fun anObjectThatFitsNoLineIsRefusedOnThePhone() =
        runTest {
            computer.objects[NOTE_TYPE] = emptyList()
            notes.waiting["a"] = "x".repeat(MAX_PUSH_BYTES)
            synced()
            assertEquals(0, computer.asked("sync-put").size)
            assertEquals(mapOf("a" to "invalid sync request"), notes.refused)
        }
}
