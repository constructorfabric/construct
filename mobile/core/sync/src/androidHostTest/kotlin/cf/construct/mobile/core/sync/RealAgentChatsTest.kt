package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerAccess
import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.connection.ComputerReach
import cf.construct.mobile.core.database.FORMAT_TYPES
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.ConversationOrigin
import cf.construct.mobile.core.model.DELETE_ALL_CONVERSATIONS
import kotlinx.coroutines.flow.first
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

private const val PHONE_CHAT = "7b1f3c52-0d0e-4f3e-9a52-3e0c6f4a1b10"
private const val COMPUTER_CHAT = "c1b2f6a4-1c61-4d6e-8f0a-5a1e5f0b9c01"
private const val FIRST_LINE = "2026-11-01T10:00:00Z"
private const val SECOND_LINE = "2026-11-01T10:00:02Z"
private const val FIRST_TURN = "2026-11-04T10:00:01Z"
private const val SECOND_TURN = "2026-11-04T10:00:02Z"
private const val THIRD_TURN = "2026-11-04T10:00:03Z"
private const val COMPUTER_LATER = "2026-11-02T09:00:00Z"
private const val COMPUTER_TURN = "2026-11-05T09:00:00Z"
private const val COMPUTER_REPLY = "2026-11-05T09:00:05Z"
private const val PHONE_NEXT_TURN = "2026-11-05T09:10:00Z"

/** The chats between the phone and the agent's own test program, a real process: turns, forks and deletes both ways. */
class RealAgentChatsTest : RealAgentTest() {
    /** The computer as a program before the types was: it tells of none, and has the older commands of the chats. */
    private fun older(inner: ComputerAccess) =
        object : ComputerAccess {
            override suspend fun <T> reach(block: (ComputerChannel) -> T): ComputerReach<T> =
                inner.reach { channel ->
                    block(
                        object : ComputerChannel by channel {
                            override fun ask(request: JsonObject): JsonObject {
                                val reply = channel.ask(request)
                                val old = mapOf("format" to JsonPrimitive(FORMAT_TYPES - 1))
                                return if ("format" in reply) JsonObject(reply - "types" + old) else reply
                            }
                        },
                    )
                }
        }

    private fun chatData(name: String) =
        data(name).apply {
            chats = listOf(MadeUpData.chatOf(COMPUTER_CHAT, "Plan", computerLines()))
            write()
        }

    private fun computerLines() =
        listOf(message("user", "Plan my week", FIRST_LINE), message("assistant", "Start on Monday.", SECOND_LINE))

    private fun said(
        id: String,
        role: ChatRole,
        text: String,
        time: String,
        origin: String = "phone",
    ) = driver.phoneSays(id, role, text, time, origin)

    private fun JsonObject.texts() =
        getValue("items").jsonArray.map {
            it.jsonObject
                .getValue("text")
                .jsonPrimitive.content
        }

    private fun JsonObject.field(name: String) = get(name)?.jsonPrimitive?.content

    private fun times(command: String) = asked.count { it == command }

    private fun onPhone(id: String) = copy.messages(id)?.map { it.text }

    @Test
    fun aChatStartedOnThePhoneReachesTheAgentOnceBeforeTheCopyIsRead() {
        val data = chatData("a")
        pair(start("a", data))
        sync()
        said(PHONE_CHAT, ChatRole.USER, "Hello", FIRST_TURN)
        said(PHONE_CHAT, ChatRole.ASSISTANT, "Hi there", SECOND_TURN)
        asked.clear()

        assertEquals(SyncResult.Done, sync())

        assertEquals(1, times(TURNS_TYPE))
        assertTrue(asked.indexOf(TURNS_TYPE) < asked.indexOf(CHAT_TYPE), "the push comes before the copy")
        val held = checkNotNull(data.held(PHONE_CHAT))
        assertEquals(listOf("Hello", "Hi there"), held.texts())
        assertEquals("phone", held.field("origin"))
        assertEquals(listOf("Hello", "Hi there"), onPhone(PHONE_CHAT))
        assertEquals(ConversationOrigin.PHONE, copy.conversations().single { it.id == PHONE_CHAT }.origin)
        assertEquals(emptyList(), copy.chatsToSend())

        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("sync-check"), asked)
        assertEquals(listOf("Hello", "Hi there"), checkNotNull(data.held(PHONE_CHAT)).texts())
    }

    @Test
    fun aTurnInAChatOfTheComputerFollowsItsLastLineAndLeavesOneChat() {
        val data = chatData("a")
        pair(start("a", data))
        sync()
        said(COMPUTER_CHAT, ChatRole.USER, "And Tuesday?", FIRST_TURN, origin = "computer")
        asked.clear()

        assertEquals(SyncResult.Done, sync())

        assertEquals(1, times(TURNS_TYPE))
        val expected = listOf("Plan my week", "Start on Monday.", "And Tuesday?")
        assertEquals(expected, checkNotNull(data.held(COMPUTER_CHAT)).texts())
        assertEquals(1, data.chats.size)
        assertEquals(expected, onPhone(COMPUTER_CHAT))
        assertEquals(listOf(COMPUTER_CHAT), copy.conversations().map { it.id })

        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("sync-check"), asked)
        assertEquals(expected, checkNotNull(data.held(COMPUTER_CHAT)).texts())
    }

    @Test
    fun aChatStartedOnThePhoneTheComputerWentOnInShowsItsLinesAndTheNextTurnFollowsThem() {
        val data = chatData("a")
        pair(start("a", data))
        sync()
        said(PHONE_CHAT, ChatRole.USER, "Hello", FIRST_TURN)
        said(PHONE_CHAT, ChatRole.ASSISTANT, "Hi there", SECOND_TURN)
        assertEquals(SyncResult.Done, sync())
        // The person goes on in the same chat on the computer.
        val held = checkNotNull(data.held(PHONE_CHAT))
        val items =
            held.getValue("items").jsonArray.map { it.jsonObject } +
                listOf(message("user", "And here?", COMPUTER_TURN), message("assistant", "Here too.", COMPUTER_REPLY))
        data.chats =
            data.chats.map {
                if (it.field("id") == PHONE_CHAT) {
                    MadeUpData.chatOf(PHONE_CHAT, held.field("title").orEmpty(), items, origin = "phone")
                } else {
                    it
                }
            }
        data.write()
        asked.clear()

        assertEquals(SyncResult.Done, sync())

        val expected = listOf("Hello", "Hi there", "And here?", "Here too.")
        assertEquals(0, times(TURNS_TYPE))
        assertEquals(expected, onPhone(PHONE_CHAT))
        assertEquals(ConversationOrigin.PHONE, copy.conversations().single { it.id == PHONE_CHAT }.origin)
        assertEquals(emptyList(), copy.chatsToSend())

        // The phone's next turn follows the computer's last line: no fork, one chat on each side.
        said(PHONE_CHAT, ChatRole.USER, "Thanks", PHONE_NEXT_TURN)
        asked.clear()
        assertEquals(SyncResult.Done, sync())

        assertEquals(1, times(TURNS_TYPE))
        assertEquals(expected + "Thanks", checkNotNull(data.held(PHONE_CHAT)).texts())
        assertEquals(setOf(COMPUTER_CHAT, PHONE_CHAT), data.chats.map { it.field("id") }.toSet())
        assertEquals(expected + "Thanks", onPhone(PHONE_CHAT))
        assertEquals(setOf(COMPUTER_CHAT, PHONE_CHAT), copy.conversations().map { it.id }.toSet())

        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("sync-check"), asked)
    }

    @Test
    fun aChatBothSidesWroteInLeavesBothChatsOnThePhone() {
        val data = chatData("a")
        pair(start("a", data))
        sync()
        said(COMPUTER_CHAT, ChatRole.USER, "From the phone", FIRST_TURN, origin = "computer")
        // Meanwhile the computer wrote in the same chat.
        val later = computerLines() + message("user", "From the computer", COMPUTER_LATER)
        data.chats = listOf(MadeUpData.chatOf(COMPUTER_CHAT, "Plan", later))
        data.write()
        asked.clear()

        assertEquals(SyncResult.Done, sync())

        assertEquals(1, times(TURNS_TYPE))
        val held = data.reload().chats
        assertEquals(2, held.size)
        val fork = held.single { it.field("id") != COMPUTER_CHAT }
        val forkId = checkNotNull(fork.field("id"))
        assertEquals("continued", fork.field("origin"))
        assertEquals(listOf("Plan my week", "Start on Monday.", "From the phone"), fork.texts())
        assertEquals(
            listOf("Plan my week", "Start on Monday.", "From the computer"),
            checkNotNull(data.held(COMPUTER_CHAT)).texts(),
        )
        assertEquals(setOf(COMPUTER_CHAT, forkId), copy.conversations().map { it.id }.toSet())
        assertEquals(listOf("Plan my week", "Start on Monday.", "From the phone"), onPhone(forkId))
        assertEquals(ConversationOrigin.CONTINUED, copy.conversations().single { it.id == forkId }.origin)
        assertEquals(listOf("Plan my week", "Start on Monday.", "From the computer"), onPhone(COMPUTER_CHAT))

        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("sync-check"), asked)
        assertEquals(2, data.reload().chats.size)
    }

    @Test
    fun theChatsGoBothWaysWithAComputerFromBeforeTheTypes() {
        val data = chatData("a")
        pair(start("a", data))
        engine = SyncEngine(older(counting(phone)), copy)
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("Plan my week", "Start on Monday."), onPhone(COMPUTER_CHAT))
        said(COMPUTER_CHAT, ChatRole.USER, "And Tuesday?", FIRST_TURN, origin = "computer")
        said(PHONE_CHAT, ChatRole.USER, "Hello", SECOND_TURN)
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("Hello"), checkNotNull(data.held(PHONE_CHAT)).texts())
        copy.deletePhoneConversations(COMPUTER_CHAT)
        assertEquals(SyncResult.Done, sync())

        assertNotNull(checkNotNull(data.held(COMPUTER_CHAT)).field("deleted_at"))
        assertEquals(listOf(PHONE_CHAT), copy.conversations().map { it.id })
        assertEquals(listOf(2, 1), listOf("sync-push-chat", "sync-delete-chat").map(::times))
        assertTrue("sync-chats" in asked && "sync-chat" in asked)
        assertTrue(asked.none { it in CHAT_TYPES || it == OBJECTS || it == PUT })

        // The computer is updated: the chats the phone holds are the same, and nothing is sent again.
        engine = SyncEngine(counting(phone), copy)
        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(0, times(TURNS_TYPE) + times(DELETE_TYPE) + times(LINE_TYPE))
        assertEquals(listOf("Hello"), onPhone(PHONE_CHAT))
    }

    @Test
    fun aDeleteReachesTheAgentOnceAndTheChatStaysGone() {
        val data = chatData("a")
        pair(start("a", data))
        sync()
        copy.deletePhoneConversations(COMPUTER_CHAT)
        assertEquals(emptyList(), copy.conversations())
        asked.clear()

        assertEquals(SyncResult.Done, sync())

        assertEquals(1, times(DELETE_TYPE))
        assertNotNull(checkNotNull(data.held(COMPUTER_CHAT)).field("deleted_at"))
        assertEquals(emptyList(), copy.conversations())

        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("sync-check"), asked)
        assertEquals(emptyList(), copy.conversations())
    }

    @Test
    fun aChatTheComputerDeletedIsHiddenAndTakesNoTurnsFromThePhone() {
        val data = chatData("a")
        pair(start("a", data))
        sync()
        said(COMPUTER_CHAT, ChatRole.USER, "Too late", FIRST_TURN, origin = "computer")
        data.chats = listOf(MadeUpData.chatOf(COMPUTER_CHAT, "Plan", computerLines(), deletedAt = COMPUTER_LATER))
        data.write()
        asked.clear()

        assertEquals(SyncResult.Done, sync())

        assertEquals(1, times(TURNS_TYPE))
        assertEquals(emptyList(), copy.conversations())
        assertEquals(listOf("Plan my week", "Start on Monday."), checkNotNull(data.held(COMPUTER_CHAT)).texts())

        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("sync-check"), asked)
    }

    @Test
    fun deleteEverythingStillEmptiesThePhoneAndTheAgentHearsOfTheChatItHeldOnce() {
        val data = chatData("a")
        pair(start("a", data))
        said(PHONE_CHAT, ChatRole.USER, "Hello", FIRST_TURN)
        sync()
        assertEquals(listOf("Hello"), checkNotNull(data.held(PHONE_CHAT)).texts())

        copy.deletePhoneConversations(DELETE_ALL_CONVERSATIONS)
        assertEquals(listOf(COMPUTER_CHAT), copy.conversations().map { it.id })
        asked.clear()

        assertEquals(SyncResult.Done, sync())

        assertEquals(1, times(DELETE_TYPE))
        assertNotNull(checkNotNull(data.held(PHONE_CHAT)).field("deleted_at"))
        assertEquals(listOf(COMPUTER_CHAT), copy.conversations().map { it.id })
        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("sync-check"), asked)
    }

    @Test
    fun aChatThePhoneStartedAndTheAgentForgotIsSentAgainFromItsStart() {
        val data = chatData("a")
        pair(start("a", data))
        said(PHONE_CHAT, ChatRole.USER, "Hello", FIRST_TURN)
        said(PHONE_CHAT, ChatRole.ASSISTANT, "Hi there", SECOND_TURN)
        sync()
        assertEquals(listOf("Hello", "Hi there"), checkNotNull(data.held(PHONE_CHAT)).texts())
        data.chats = data.reload().chats.filter { it.field("id") != PHONE_CHAT }
        data.write()
        said(PHONE_CHAT, ChatRole.USER, "Again", THIRD_TURN)
        asked.clear()

        assertEquals(SyncResult.Done, sync())

        // The agent does not know the place the first push follows, and the whole chat goes again from its start.
        assertEquals(2, times(TURNS_TYPE))
        assertEquals(listOf("Hello", "Hi there", "Again"), checkNotNull(data.held(PHONE_CHAT)).texts())
        assertEquals(listOf("Hello", "Hi there", "Again"), onPhone(PHONE_CHAT))
        assertEquals(emptyList(), copy.chatsToSend())
    }
}
