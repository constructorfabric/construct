package cf.construct.mobile.core.sync

import app.cash.sqldelight.driver.jdbc.sqlite.JdbcSqliteDriver
import cf.construct.mobile.core.connection.ComputerLink
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.FORMAT_TYPES
import cf.construct.mobile.core.database.sql.ConstructDatabase
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.ConversationOrigin
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Instant

private const val DELETED_AT = "2026-11-10T11:00:00Z"
private const val COMPUTER_DELETED_AT = "2026-11-05T10:00:00Z"
private const val FIRST_LINE_TIME = "2026-11-01T10:00:00Z"
private const val SECOND_LINE_TIME = "2026-11-01T10:00:05Z"
private const val LINE_LIMIT = 16 * 1024

/** To a computer that has the chats as types. */
class SyncPushTest : ChatsSentTest(FORMAT_TYPES)

/** To a computer that has only the older commands of the chats: the rules are the same. */
class SyncPushToOlderTest : ChatsSentTest(format = 3)

/** With a computer that has types, and its chats by the older commands only. */
class SyncPushToOlderChatsTest : ChatsSentTest(FORMAT_TYPES, chatsAsTypes = false)

/** What the sync sends to the computer: the phone's chats, its turns in the computer's chats, and its deletes. */
abstract class ChatsSentTest(
    private val format: Int,
    chatsAsTypes: Boolean = true,
) {
    private val driver = JdbcSqliteDriver(JdbcSqliteDriver.IN_MEMORY).also { ConstructDatabase.Schema.create(it) }
    private val copy = CopyStore(driver, now = { DELETED_AT })
    private val computer =
        FakeComputer().also {
            it.format = format
            it.chatsAsTypes = chatsAsTypes
        }
    private val engine = SyncEngine(computer, copy, now = { "2026-11-10T12:00:00Z" })

    /** A test that passes by the wrong requests would say nothing of the computer it is about. */
    @AfterTest
    fun theChatsWereAskedTheWayTheComputerHasThem() = assertTrue(computer.chatsWereAskedItsWay())

    private fun at(second: Int) = "2026-11-04T10:%02d:%02dZ".format(second / 60, second % 60)

    /** A line the person or the model said on the phone, written as the phone's chat writes it. */
    private fun say(
        id: String,
        role: ChatRole,
        text: String,
        time: String,
        origin: String = "phone",
    ) = driver.phoneSays(id, role, text, time, origin)

    private fun user(
        id: String,
        text: String,
        second: Int,
    ) = say(id, ChatRole.USER, text, at(second))

    private fun assistant(
        id: String,
        text: String,
        second: Int,
    ) = say(id, ChatRole.ASSISTANT, text, at(second))

    /** A chat the computer holds, of two lines. */
    private fun computerChat(
        id: String,
        title: String = "First",
    ) {
        computer.chats[id] =
            FakeComputer.FakeChat(
                title,
                FIRST_LINE_TIME,
                listOf(message("user", "Hi", FIRST_LINE_TIME), message("assistant", "Hello", SECOND_LINE_TIME)),
            )
    }

    /** The computer deletes the chat [id]: it keeps the time, and drops the title and the lines. */
    private fun computerDeletes(id: String) {
        computer.chats.getValue(id).apply {
            deletedAt = COMPUTER_DELETED_AT
            title = ""
            items = emptyList()
        }
    }

    /** Both sides write into the copied chat `c1`: the phone adds a turn, and the computer adds a line before it. */
    private suspend fun bothSidesWroteInC1() {
        computerChat("c1")
        engine.sync()
        user("c1", "From the phone", 1)
        computer.chats.getValue("c1").items += message("user", "From the computer", at(0))
    }

    /** The lines the computer holds of a chat, none when it holds no such chat. */
    private fun onComputer(id: String): List<String> =
        computer.chats[id]
            ?.items
            .orEmpty()
            .map { (it["text"] ?: it["line"])!!.jsonPrimitive.content }

    private fun onPhone(id: String): List<String>? = copy.messages(id)?.map { it.text }

    private fun pushes(): List<JsonObject> = computer.asked("sync-push-chat")

    /** The ids of the chats the phone asked the computer to delete, in the order it asked. */
    private fun deletesAsked(): List<String> =
        computer.asked("sync-delete-chat").map { it.getValue("id").jsonPrimitive.content }

    private fun JsonObject.turns(): List<JsonObject> = getValue("turns").jsonArray.map { it.jsonObject }

    private fun JsonObject.seen(): String? = (get("seen") as? JsonPrimitive)?.takeIf { it.isString }?.content

    private fun String.hasLoneSurrogate(): Boolean =
        indices.any { at ->
            (this[at].isHighSurrogate() && getOrNull(at + 1)?.isLowSurrogate() != true) ||
                (this[at].isLowSurrogate() && getOrNull(at - 1)?.isHighSurrogate() != true)
        }

    @Test
    fun aChatStartedOnThePhoneReachesTheComputerOnceBeforeTheCopyIsRead() =
        runTest {
            user("p1", "Hello", 1)
            assistant("p1", "Hi there", 2)

            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(listOf("sync-check", "sync-push-chat"), computer.commands().take(2))
            val push = pushes().single()
            assertEquals("p1", push.getValue("id").jsonPrimitive.content)
            assertNull(push.seen())
            assertEquals(listOf("user", "assistant"), push.turns().map { it.getValue("role").jsonPrimitive.content })
            assertEquals(listOf(at(1), at(2)), push.turns().map { it.getValue("time").jsonPrimitive.content })
            assertEquals(listOf("Hello", "Hi there"), onComputer("p1"))
            assertEquals("phone", computer.chats.getValue("p1").origin)
            // The chat is the phone's own: the copy keeps its lines and does not read them back.
            assertEquals(listOf("Hello", "Hi there"), onPhone("p1"))
            assertEquals(ConversationOrigin.PHONE, copy.conversations().single().origin)
            assertEquals(emptyList(), copy.chatsToSend())
            assertTrue(computer.asked("sync-chat").none { it["id"] == JsonPrimitive("p1") })

            computer.requests.clear()
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(listOf("sync-check"), computer.commands())
        }

    @Test
    fun aTurnInAChatOfTheComputerFollowsTheLineThePhoneLastSaw() =
        runTest {
            computerChat("c1")
            engine.sync()
            assertEquals(emptyList(), pushes())
            user("c1", "Next", 1)
            assistant("c1", "Done", 2)
            computer.requests.clear()

            assertEquals(SyncResult.Done, engine.sync())

            val push = pushes().single()
            assertEquals(SECOND_LINE_TIME, push.seen())
            assertEquals(listOf("Next", "Done"), push.turns().map { it.getValue("text").jsonPrimitive.content })
            assertEquals(listOf("Hi", "Hello", "Next", "Done"), onComputer("c1"))
            assertEquals(listOf("Hi", "Hello", "Next", "Done"), onPhone("c1"))
            assertEquals(ConversationOrigin.COMPUTER, copy.conversations().single().origin)
            // What the phone sent is not read back.
            assertEquals(emptyList(), computer.asked("sync-chat"))

            computer.requests.clear()
            engine.sync()
            assertEquals(listOf("sync-check"), computer.commands())
        }

    @Test
    fun aChatOfThePhoneTheComputerGoesOnInShowsItsLinesAndTheNextTurnFollowsThem() =
        runTest {
            user("p1", "Hello", 1)
            assistant("p1", "Hi there", 2)
            engine.sync()
            computer.chats.getValue("p1").items +=
                listOf(message("user", "From the computer", at(10)), message("assistant", "Answer", at(11)))
            computer.requests.clear()

            assertEquals(SyncResult.Done, engine.sync())

            // The phone reads what it lacks, from the line it stops at, and shows it after its own lines.
            assertEquals(listOf("Hello", "Hi there", "From the computer", "Answer"), onPhone("p1"))
            val after =
                computer
                    .asked("sync-chat")
                    .single()
                    .getValue("after")
                    .jsonPrimitive.content
                    .toInt()
            assertEquals(2, after)
            // It is still the chat the person started on the phone, with nothing left to send.
            assertEquals(ConversationOrigin.PHONE, copy.conversations().single().origin)
            assertEquals(emptyList(), copy.chatsToSend())
            assertEquals(emptyList(), pushes())

            computer.requests.clear()
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(listOf("sync-check"), computer.commands())

            // The person goes on on the phone: the turn follows the computer's last line, and nothing forks.
            user("p1", "Back on the phone", 20)
            computer.requests.clear()
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(at(11), pushes().single().seen())
            assertEquals(
                listOf("Hello", "Hi there", "From the computer", "Answer", "Back on the phone"),
                onComputer("p1"),
            )
            assertEquals(setOf("p1"), computer.chats.keys)
            assertEquals(
                listOf("Hello", "Hi there", "From the computer", "Answer", "Back on the phone"),
                onPhone("p1"),
            )
            assertEquals(emptyList(), copy.chatsToSend())
        }

    @Test
    fun aDeleteReachesTheComputerOnceAndTheChatStaysGone() =
        runTest {
            computerChat("c1")
            user("p1", "Mine", 1)
            engine.sync()
            copy.deletePhoneConversations("c1")
            copy.deletePhoneConversations("p1")
            assertEquals(emptyList(), copy.conversations())
            computer.requests.clear()

            assertEquals(SyncResult.Done, engine.sync())

            val deletes = computer.asked("sync-delete-chat")
            assertEquals(setOf("c1", "p1"), deletes.map { it.getValue("id").jsonPrimitive.content }.toSet())
            assertEquals(listOf(DELETED_AT, DELETED_AT), deletes.map { it.getValue("time").jsonPrimitive.content })
            assertEquals(DELETED_AT, computer.chats.getValue("c1").deletedAt)
            assertEquals(emptyList(), computer.chats.getValue("c1").items)
            assertEquals(emptyList(), copy.pendingDeletes())
            assertEquals(emptyList(), copy.conversations())

            computer.requests.clear()
            engine.sync()
            assertEquals(listOf("sync-check"), computer.commands())
            assertEquals(emptyList(), copy.conversations())
        }

    @Test
    fun aChatTheComputerDeletedIsHiddenOnThePhoneAndKeepsItsDeletedFlag() =
        runTest {
            computerChat("c1")
            computerChat("c2", "Second")
            computer.chats["c3"] =
                FakeComputer.FakeChat("", "2026-11-02T10:00:00Z", emptyList(), deletedAt = "2026-11-03T10:00:00Z")
            engine.sync()
            assertEquals(listOf("c1", "c2"), copy.conversations().map { it.id }.sorted())
            assertNull(copy.messages("c3"))

            computerDeletes("c2")
            computer.requests.clear()
            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(listOf("c1"), copy.conversations().map { it.id })
            assertNull(copy.messages("c2"))
            assertEquals(emptyList(), computer.asked("sync-chat"))
            // A chat the computer deleted is never sent a turn or a delete.
            assertEquals(emptyList(), pushes())
            assertEquals(emptyList(), computer.asked("sync-delete-chat"))
            assertEquals(emptyList(), copy.pendingDeletes())
        }

    @Test
    fun aSyncThatIsCutSendsNoTurnTwiceAndLosesNone() =
        runTest {
            computerChat("c1")
            computerChat("c2", "Second")
            engine.sync()
            user("c1", "Next", 1)
            user("p1", "One", 2)
            assistant("p1", "Two", 3)
            user("p1", "Three", 4)
            copy.deletePhoneConversations("c2")

            // Every step of the way: the channel is lost after one request, two, three and so on, until it is not lost.
            var asked = 0
            var result: SyncResult
            val sent = mutableListOf<String>()
            do {
                asked++
                computer.lostAfter = asked
                computer.requests.clear()
                result = engine.sync()
                sent += pushes().flatMap { it.turns() }.map { it.getValue("text").jsonPrimitive.content }
                if (result != SyncResult.Done) assertEquals(SyncResult.Missed(ComputerLink.Unreachable), result)
                // Whatever got through is there once, in order, and never more than was said.
                assertTrue(listOf("Hi", "Hello", "Next").take(onComputer("c1").size) == onComputer("c1"), "c1 $asked")
                assertTrue(listOf("One", "Two", "Three").take(onComputer("p1").size) == onComputer("p1"), "p1 $asked")
            } while (result != SyncResult.Done)
            assertTrue(asked > 3, "the sync needs several requests")

            computer.lostAfter = null
            // Over all the syncs that were cut, each turn went to the computer once, none twice and none was lost.
            assertEquals(listOf("Next", "One", "Three", "Two"), sent.sorted())
            assertEquals(listOf("Hi", "Hello", "Next"), onComputer("c1"))
            assertEquals(listOf("One", "Two", "Three"), onComputer("p1"))
            assertNotNull(computer.chats.getValue("c2").deletedAt)
            assertEquals(emptyList(), copy.chatsToSend())
            assertEquals(emptyList(), copy.pendingDeletes())
            computer.requests.clear()
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(listOf("sync-check"), computer.commands())
        }

    @Test
    fun aPushWhoseAnswerWasLostIsSentAgainAndTheComputerAddsNothing() =
        runTest {
            user("p1", "One", 1)
            assistant("p1", "Two", 2)
            var lost = false
            computer.dropAnswer = { request ->
                (request["cmd"] == JsonPrimitive("sync-push-chat") && !lost).also { if (it) lost = true }
            }

            assertEquals(SyncResult.Missed(ComputerLink.Unreachable), engine.sync())
            assertEquals(listOf("One", "Two"), onComputer("p1"))
            assertEquals(listOf("p1"), copy.chatsToSend())

            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(2, pushes().size)
            assertEquals(pushes().first(), pushes().last())
            assertEquals(listOf("One", "Two"), onComputer("p1"))
            assertEquals(emptyList(), copy.chatsToSend())
        }

    @Test
    fun aChatBothSidesWroteInLeavesBothChatsOnThePhone() =
        runTest {
            bothSidesWroteInC1()
            computer.requests.clear()

            assertEquals(SyncResult.Done, engine.sync())

            val fork = computer.chats.keys.single { it != "c1" }
            assertEquals(listOf("Hi", "Hello", "From the computer"), onComputer("c1"))
            assertEquals(listOf("Hi", "Hello", "From the phone"), onComputer(fork))
            assertEquals("continued", computer.chats.getValue(fork).origin)
            assertEquals(listOf("Hi", "Hello", "From the computer"), onPhone("c1"))
            assertEquals(listOf("Hi", "Hello", "From the phone"), onPhone(fork))
            val origins = copy.conversations().associate { it.id to it.origin }
            assertEquals(mapOf("c1" to ConversationOrigin.COMPUTER, fork to ConversationOrigin.CONTINUED), origins)
            assertEquals(emptyList(), copy.chatsToSend())

            // The phone goes on in the fork, and nothing is forked again.
            user(fork, "More", 2)
            computer.requests.clear()
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(listOf("Hi", "Hello", "From the phone", "More"), onComputer(fork))
            assertEquals(setOf("c1", fork), computer.chats.keys)
        }

    @Test
    fun aForkWhoseAnswerWasLostIsNotMadeTwice() =
        runTest {
            bothSidesWroteInC1()
            var lost = false
            computer.dropAnswer = { request ->
                (request["cmd"] == JsonPrimitive("sync-push-chat") && !lost).also { if (it) lost = true }
            }

            assertEquals(SyncResult.Missed(ComputerLink.Unreachable), engine.sync())
            assertEquals(2, computer.chats.size)
            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(2, computer.chats.size)
            val fork = computer.chats.keys.single { it != "c1" }
            assertEquals(listOf("Hi", "Hello", "From the phone"), onPhone(fork))
            assertEquals(listOf("Hi", "Hello", "From the computer"), onPhone("c1"))
        }

    @Test
    fun aChatTheComputerDeletedWhileThePhoneContinuedItDropsTheTurns() =
        runTest {
            computerChat("c1")
            engine.sync()
            user("c1", "Too late", 1)
            computerDeletes("c1")

            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(emptyList(), onComputer("c1"))
            assertEquals(emptyList(), copy.conversations())
            assertEquals(emptyList(), copy.chatsToSend())
            assertEquals(emptyList(), copy.pendingDeletes())
            assertEquals(1, pushes().size)
        }

    @Test
    fun aForkTheComputerDeletedIsNotMadeAgainAndThePhonesTurnsAreDropped() =
        runTest {
            bothSidesWroteInC1()
            computer.chats["c1~fork~${at(1)}"] =
                FakeComputer.FakeChat("", FIRST_LINE_TIME, emptyList(), "continued", COMPUTER_DELETED_AT)

            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(listOf("c1", "c1~fork~${at(1)}"), computer.chats.keys.toList())
            assertEquals(listOf("Hi", "Hello", "From the computer"), onPhone("c1"))
            assertEquals(listOf("c1"), copy.conversations().map { it.id })
            assertEquals(emptyList(), copy.chatsToSend())
            assertEquals(1, pushes().size)
        }

    @Test
    fun aComputerOfAnOlderFormatGetsNothingItDoesNotTake() =
        runTest {
            computerChat("c1")
            engine.sync()
            user("p1", "Mine", 1)
            user("c1", "Next", 2)
            copy.deletePhoneConversations("c1")
            computer.requests.clear()

            computer.format = 1
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(emptyList(), pushes())
            assertEquals(emptyList(), computer.asked("sync-delete-chat"))
            assertEquals(listOf("p1"), copy.chatsToSend())

            // Format 2 takes the phone's chats and turns, and not yet its deletes.
            computer.format = 2
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(listOf("Mine"), onComputer("p1"))
            assertEquals(emptyList(), computer.asked("sync-delete-chat"))
            assertEquals(listOf("c1"), copy.pendingDeletes().map { it.id })

            computer.format = format
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(1, computer.asked("sync-delete-chat").size)
            assertEquals(emptyList(), copy.pendingDeletes())
        }

    @Test
    fun aTurnTooLongForOnePushGoesAsTurnsOfTheSameRoleAndTheLineIsNeverOverTheLimit() =
        runTest {
            val text = "word \"quoted\" é\n".repeat(3000)
            user("p1", text, 1)
            assistant("p1", "Short", 2)

            assertEquals(SyncResult.Done, engine.sync())

            val sent = pushes()
            assertTrue(sent.size > 2, "the turn needs several pushes")
            assertTrue(sent.all { it.toString().encodeToByteArray().size <= LINE_LIMIT })
            val parts = computer.chats.getValue("p1").items
            val longParts = parts.dropLast(1)
            assertTrue(longParts.all { it["role"] == JsonPrimitive("user") })
            assertEquals(text, longParts.joinToString("") { it["text"]!!.jsonPrimitive.content })
            assertEquals("Short", parts.last()["text"]!!.jsonPrimitive.content)
            // The pushes follow one another: each one starts after the last turn of the one before.
            assertNull(sent.first().seen())
            sent.zipWithNext().forEach { (before, after) ->
                assertEquals(
                    before
                        .turns()
                        .last()["time"]!!
                        .jsonPrimitive.content,
                    after.seen(),
                )
            }
            // The copy holds the same lines, so what it holds and what the computer holds agree turn by turn.
            assertEquals(parts.map { it["text"]!!.jsonPrimitive.content }, onPhone("p1"))
            val times = parts.map { Instant.parse(it["time"]!!.jsonPrimitive.content) }
            assertTrue(times.zipWithNext().all { (before, after) -> before < after })
            assertEquals(emptyList(), copy.chatsToSend())
        }

    @Test
    fun aRunOfMoreThanTwoHundredTurnsGoesInSeveralPushesInOrder() =
        runTest {
            repeat(450) { number ->
                say("p1", if (number % 2 == 0) ChatRole.USER else ChatRole.ASSISTANT, "turn $number", at(number + 1))
            }

            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(listOf(200, 200, 50), pushes().map { it.turns().size })
            assertEquals(List(450) { "turn $it" }, onComputer("p1"))
            assertEquals(listOf(null, at(200), at(400)), pushes().map { it.seen() })
            assertEquals(emptyList(), copy.chatsToSend())
        }

    @Test
    fun aComputerThatForgotAChatThePhoneSentGetsItSentAgainFromItsStart() =
        runTest {
            user("p1", "One", 1)
            assistant("p1", "Two", 2)
            engine.sync()
            computer.chats.remove("p1")
            user("p1", "Three", 3)
            computer.requests.clear()

            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(listOf(at(2), null), pushes().map { it.seen() })
            assertEquals(listOf("One", "Two", "Three"), onComputer("p1"))
            assertEquals(listOf("One", "Two", "Three"), onPhone("p1"))
            assertEquals(emptyList(), copy.chatsToSend())
        }

    @Test
    fun aPlaceTheComputerDoesNotKnowInItsOwnChatIsLeftAndNotSentInALoop() =
        runTest {
            computerChat("c1")
            engine.sync()
            user("c1", "Next", 1)
            computer.chats.getValue("c1").items =
                listOf(message("user", "Rewritten", "2026-11-02T10:00:00Z"))
            computer.requests.clear()

            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(1, pushes().size)
            assertEquals(listOf("Rewritten"), onComputer("c1"))
        }

    @Test
    fun aComputerThatCannotTakeATurnNowIsAskedAgainAtTheNextSyncAndTheCopyGoesOn() =
        runTest {
            computer.facts = listOf(fact("f1"))
            user("p1", "One", 1)
            user("p2", "Two", 2)
            computer.refusePush = { "busy" }

            assertEquals(SyncResult.Done, engine.sync())

            // One refusal stops the sending for this run, and the facts are still copied.
            assertEquals(1, pushes().size)
            assertEquals(listOf("f1"), copy.facts().facts.map { it.factId })
            assertEquals(listOf("p1", "p2"), copy.chatsToSend())

            computer.refusePush = { null }
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(listOf("One"), onComputer("p1"))
            assertEquals(listOf("Two"), onComputer("p2"))
            assertEquals(emptyList(), copy.chatsToSend())
        }

    @Test
    fun aChatTheComputerWillNotTakeIsLeftAndTheOthersAreSent() =
        runTest {
            user("p1", "One", 1)
            user("p2", "Two", 2)
            computer.refusePush = { request ->
                if (request["id"] == JsonPrimitive("p1")) "invalid chat" else null
            }

            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(listOf("Two"), onComputer("p2"))
            assertEquals(setOf("p2"), computer.chats.keys)
            assertEquals(listOf("p1"), copy.chatsToSend())
        }

    @Test
    fun aComputerThatIsErasingWhenAPushArrivesCutsTheSyncAndKeepsTheTurns() =
        runTest {
            user("p1", "One", 1)
            computer.refusePush = { "erasing" }

            assertEquals(SyncResult.Cut, engine.sync())
            assertEquals(listOf("p1"), copy.chatsToSend())
            assertEquals(listOf("One"), onPhone("p1"))

            computer.refusePush = { null }
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(listOf("One"), onComputer("p1"))
        }

    @Test
    fun aCopyMadeBeforeLinesHadTimesGetsThemAtTheFirstSyncAndTheChatIsThenContinued() =
        runTest {
            computerChat("c1")
            engine.sync()
            // The copy as the migration leaves it: the lines have no times, and the chats token is cleared.
            driver.execute(null, "UPDATE message SET time = NULL", 0)
            driver.execute(null, "UPDATE sync SET chats_token = NULL", 0)
            computer.requests.clear()

            assertEquals(SyncResult.Done, engine.sync())

            assertTrue(computer.asked("sync-chat").isNotEmpty(), "the chat is read again")
            user("c1", "Next", 1)
            computer.requests.clear()
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(SECOND_LINE_TIME, pushes().single().seen())
            assertEquals(listOf("Hi", "Hello", "Next"), onComputer("c1"))
            assertEquals(listOf("Hi", "Hello", "Next"), onPhone("c1"))
            assertEquals(emptyList(), copy.chatsToSend())
        }

    @Test
    fun aDeleteMadeWhileAPushThatForksIsInFlightDeletesTheForkToo() =
        runTest {
            bothSidesWroteInC1()
            var deleted = false
            computer.beforeAnswer = { command ->
                if (command == "sync-push-chat" && !deleted) {
                    deleted = true
                    copy.deletePhoneConversations("c1")
                }
            }

            assertEquals(SyncResult.Done, engine.sync())

            // The computer made a fork for turns the person deleted meanwhile: it is not shown, and is deleted too.
            val fork = computer.chats.keys.single { it != "c1" }
            assertEquals(emptyList(), copy.conversations())
            assertEquals(setOf("c1", fork), copy.pendingDeletes().map { it.id }.toSet())
            assertEquals(emptyList(), copy.chatsToSend())

            assertEquals(SyncResult.Done, engine.sync())

            assertNotNull(computer.chats.getValue("c1").deletedAt)
            assertNotNull(computer.chats.getValue(fork).deletedAt)
            assertEquals(emptyList(), copy.conversations())
            assertEquals(emptyList(), copy.pendingDeletes())
            computer.requests.clear()
            assertEquals(SyncResult.Done, engine.sync())
            assertEquals(listOf("sync-check"), computer.commands())
        }

    @Test
    fun aDeleteTheComputerCannotTakeNowStaysPendingAndGoesAgainAtTheNextSync() =
        runTest {
            user("p1", "One", 1)
            user("p2", "Two", 2)
            engine.sync()
            copy.deletePhoneConversations("p1")
            copy.deletePhoneConversations("p2")
            computer.refuseDelete = { request -> if (request["id"] == JsonPrimitive("p1")) "busy" else "invalid chat" }

            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(listOf("p1", "p2"), copy.pendingDeletes().map { it.id })
            assertNull(computer.chats.getValue("p1").deletedAt)
            assertEquals(emptyList(), copy.conversations())

            computer.refuseDelete = { null }
            computer.requests.clear()
            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(listOf("p1", "p2"), deletesAsked())
            assertNotNull(computer.chats.getValue("p1").deletedAt)
            assertNotNull(computer.chats.getValue("p2").deletedAt)
            assertEquals(emptyList(), copy.pendingDeletes())
        }

    @Test
    fun aComputerThatIsErasingWhenADeleteArrivesCutsTheSyncAndKeepsTheDelete() =
        runTest {
            user("p1", "One", 1)
            engine.sync()
            copy.deletePhoneConversations("p1")
            computer.refuseDelete = { "erasing" }

            assertEquals(SyncResult.Cut, engine.sync())
            assertEquals(listOf("p1"), copy.pendingDeletes().map { it.id })

            computer.refuseDelete = { null }
            assertEquals(SyncResult.Done, engine.sync())
            assertNotNull(computer.chats.getValue("p1").deletedAt)
            assertEquals(emptyList(), copy.pendingDeletes())
        }

    /**
     * Where the turns are parted must not move with an update of the app or of the computer: turns whose answer was
     * lost are sent again, and the computer knows them only when they are the same ones.
     */
    @Test
    fun aTurnThatJustFitsTheOlderCommandGoesWholeToAnyComputer() =
        runTest {
            val older =
                """{"cmd":"sync-push-chat","id":"p1","seen":null,"turns":[{"role":"user","time":"${at(
                    1,
                )}","text":""}]}"""
            val text = "x".repeat(MAX_PUSH_BYTES - older.length)
            user("p1", text, 1)

            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(listOf(text), onComputer("p1"))
            assertEquals(1, pushes().size)
            assertTrue(computer.requests.all { it.toString().encodeToByteArray().size <= LINE_LIMIT })
        }

    @Test
    fun aTurnTooLongForOnePushIsNeverSplitInsideACharacter() =
        runTest {
            // Four bytes and two halves each; the prefix moves where the limit falls, so it falls inside one at times.
            val texts = listOf("", "a", "ab", "abc").map { it + "\uD83D\uDE00".repeat(9000) }
            texts.forEachIndexed { number, text -> user("p$number", text, number + 1) }

            assertEquals(SyncResult.Done, engine.sync())

            assertTrue(pushes().all { it.toString().encodeToByteArray().size <= LINE_LIMIT })
            texts.forEachIndexed { number, text ->
                val parts = onComputer("p$number")
                assertTrue(parts.size > 2, "the turn needs several pushes")
                assertTrue(parts.none { it.hasLoneSurrogate() }, "p$number is split inside a character")
                assertEquals(text, parts.joinToString(""))
                assertEquals(parts, onPhone("p$number"))
            }
        }

    @Test
    fun deleteEverythingEmptiesThePhoneAndEveryPhoneChatIsDeletedOnTheComputerOnce() =
        runTest {
            computerChat("c1")
            user("p1", "Sent", 1)
            engine.sync()
            user("p2", "Never sent", 2)

            copy.deleteEverything()

            assertEquals(emptyList(), copy.conversations())
            // A chat that was never sent may still have reached the computer, if its answer was lost: it is asked too.
            assertEquals(listOf("p1", "p2"), copy.pendingDeletes().map { it.id })
            computer.requests.clear()
            assertEquals(SyncResult.Done, engine.sync())

            assertEquals(listOf("p1", "p2"), deletesAsked())
            assertNotNull(computer.chats.getValue("p1").deletedAt)
            assertEquals(emptyList(), computer.chats.getValue("p1").items)
            assertEquals(emptyList(), pushes())
            // What the computer holds comes back; what the phone made does not.
            assertEquals(listOf("c1"), copy.conversations().map { it.id })
            assertEquals(emptyList(), copy.pendingDeletes())

            computer.requests.clear()
            engine.sync()
            assertEquals(listOf("sync-check"), computer.commands())
        }
}
