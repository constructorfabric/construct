package cf.construct.mobile.core.database

import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.ConversationOrigin
import cf.construct.mobile.core.model.DELETE_ALL_CONVERSATIONS
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** What the copy keeps so that the phone's chats, turns and deletes reach the computer once and are not lost. */
class PhoneChatSendTest {
    private val store = CopyStore(newInMemoryDriver(), now = { DELETED_AT })

    private fun line(
        role: ChatRole,
        text: String,
        time: String,
    ) = CopiedLine(ChatMessage(role, text), time)

    private fun listed(
        id: String,
        origin: String = COMPUTER_ORIGIN,
    ) = ChatUpdate(
        id,
        "Chat $id",
        FIRST_ANSWER,
        0,
        listOf(line(ChatRole.USER, "Hi", FIRST_QUESTION), line(ChatRole.ASSISTANT, "There", FIRST_ANSWER)),
        origin,
    )

    private fun sync(vararg chats: ChatUpdate) {
        store.adoptComputer("A")
        store.applySync(CopyUpdate("A", "2026-12-01T10:00:00Z", "m1", chats = ChatsUpdate("tc", chats.toList())))
    }

    private val recorded = mutableMapOf<String, Long>()

    /** What the person or the model says on the phone: the chat core's record sits at the next position of the chat. */
    private fun say(
        chat: String,
        role: ChatRole,
        text: String,
        time: String,
    ) = store.appendPhoneRecord(
        PhoneRecord(chat, time, ChatMessage(role, text)),
        nextPosition(chat),
        """{"kind":"turn"}""",
    )

    private fun nextPosition(chat: String): Long {
        val position = recorded.getOrElse(chat) { 0L }
        recorded[chat] = position + 1L
        return position
    }

    private fun texts(chat: String) = store.messages(chat)?.map { it.text }

    @Test
    fun aChatOfThePhoneHasItsTurnsToSendUntilTheComputerTakesThem() {
        say("p1", ChatRole.USER, "Mine", FIRST_QUESTION)
        say("p1", ChatRole.ASSISTANT, "Yours", FIRST_ANSWER)

        assertEquals(listOf("p1"), store.chatsToSend())
        val pending = checkNotNull(store.pendingChat("p1"))
        assertTrue(pending.phone)
        assertNull(pending.seen)
        assertEquals(listOf("Mine", "Yours"), pending.turns.map { it.text })
        assertEquals(listOf(FIRST_QUESTION, FIRST_ANSWER), pending.turns.map { it.time })

        // The next push follows what the computer took, and a late or repeated answer moves nothing back.
        store.markSent("p1", 1)
        assertEquals(FIRST_QUESTION, store.pendingChat("p1")?.seen)
        assertEquals(listOf("Yours"), store.pendingChat("p1")?.turns?.map { it.text })
        store.markSent("p1", 2)
        store.markSent("p1", 1)
        assertNull(store.pendingChat("p1"))
        assertEquals(emptyList(), store.chatsToSend())
    }

    @Test
    fun aTurnInAChatOfTheComputerFollowsTheLastLineTheComputerHolds() {
        sync(listed("c1"))
        say("c1", ChatRole.USER, "More", SECOND_QUESTION)

        val pending = checkNotNull(store.pendingChat("c1"))
        assertFalse(pending.phone)
        assertEquals(FIRST_ANSWER, pending.seen)
        assertEquals(listOf("More"), pending.turns.map { it.text })
        // The chat stays the computer's, has no native record of the phone, and the core answers from its lines.
        assertEquals(ConversationOrigin.COMPUTER, store.conversations().single().origin)
        assertEquals(emptyList(), store.chatRecords("c1"))
        val history = store.answerHistory("c1").map { Json.parseToJsonElement(it).jsonObject }
        assertEquals(listOf("Hi", "There", "More"), history.map { it.getValue("text").jsonPrimitive.content })
        assertEquals(listOf("user", "assistant", "user"), history.map { it.getValue("role").jsonPrimitive.content })
        assertEquals(
            listOf(FIRST_QUESTION, FIRST_ANSWER, SECOND_QUESTION),
            history.map { it.getValue("time").jsonPrimitive.content },
        )
        assertEquals(SECOND_QUESTION, store.conversations().single().time)
    }

    @Test
    fun aChatThatHasTurnsToSendIsNotReplacedByWhatTheComputerListsOfIt() {
        sync(listed("c1"))
        say("c1", ChatRole.USER, "More", SECOND_QUESTION)
        assertTrue(store.heldChats().single().kept)

        // The computer lists the two lines it holds, even whole: the phone's line is not lost.
        store.applySync(
            CopyUpdate("A", "2026-12-01T10:01:00Z", "m1", chats = ChatsUpdate("tc2", listOf(listed("c1")))),
        )
        assertEquals(listOf("Hi", "There", "More"), texts("c1"))

        store.markSent("c1", 3)
        assertFalse(store.heldChats().single().kept)
        assertEquals(3, store.heldChats().single().items)
    }

    @Test
    fun aForkHoldsThePhonesTurnsAndTheChatKeepsWhatTheComputerHas() {
        sync(listed("c1"))
        say("c1", ChatRole.USER, "More", SECOND_QUESTION)

        // Both sides wrote: the computer put the earlier part and the phone's turn in the fork `f1`.
        store.moveToFork("c1", "f1", 1)

        assertEquals(listOf("Hi", "There"), texts("c1"))
        assertEquals(listOf("Hi", "There", "More"), texts("f1"))
        assertEquals(ConversationOrigin.COMPUTER, store.conversations().single { it.id == "c1" }.origin)
        assertEquals(ConversationOrigin.CONTINUED, store.conversations().single { it.id == "f1" }.origin)
        assertEquals(emptyList(), store.chatsToSend())
        assertEquals(3, store.heldChats().single { it.id == "f1" }.items)
        // What the person says next goes on in the fork.
        say("f1", ChatRole.USER, "Again", THIRD_QUESTION)
        assertEquals(SECOND_QUESTION, store.pendingChat("f1")?.seen)
        assertEquals(listOf("f1"), store.chatsToSend())
    }

    @Test
    fun aChatOfThePhoneThatWasForkedBecomesTheComputersAndLosesItsNativeRecords() {
        say("p1", ChatRole.USER, "Mine", FIRST_QUESTION)
        store.markSent("p1", 1)
        say("p1", ChatRole.USER, "Later", SECOND_QUESTION)

        store.moveToFork("p1", "f1", 1)

        assertEquals(listOf("Mine"), texts("p1"))
        assertEquals(listOf("Mine", "Later"), texts("f1"))
        assertEquals(ConversationOrigin.COMPUTER, store.conversations().single { it.id == "p1" }.origin)
        assertEquals(emptyList(), store.chatRecords("p1"))
    }

    @Test
    fun aForkTheComputerDeletedMovesNothingAndKeepsTheComputersChat() {
        sync(listed("c1"))
        say("c1", ChatRole.USER, "More", SECOND_QUESTION)

        store.moveToFork("c1", null, 0)

        assertEquals(listOf("Hi", "There"), texts("c1"))
        assertEquals(listOf("c1"), store.conversations().map { it.id })
        assertEquals(emptyList(), store.chatsToSend())
    }

    @Test
    fun aChatTheComputerDeletedGoesWithTheLinesThePhoneHadNotSent() {
        sync(listed("c1"))
        say("c1", ChatRole.USER, "More", SECOND_QUESTION)

        store.markDeletedByComputer("c1", DELETED_AT)

        assertEquals(emptyList(), store.conversations())
        assertNull(store.messages("c1"))
        assertNull(store.pendingChat("c1"))
        assertEquals(emptyList(), store.chatsToSend())
        assertEquals(emptyList(), store.pendingDeletes().map { it.id })
        // It is listed as deleted, and no later list brings it back.
        store.applySync(CopyUpdate("A", "2026-12-01T10:02:00Z", "m1", chats = ChatsUpdate("tc3", listOf(listed("c1")))))
        assertEquals(emptyList(), store.conversations())
    }

    @Test
    fun aChatTheComputerListsAsDeletedIsNotShown() {
        sync(listed("c1"))
        val gone = ChatUpdate("c1", "", null, 0, emptyList(), COMPUTER_ORIGIN, DELETED_AT)
        store.applySync(CopyUpdate("A", "2026-12-01T10:03:00Z", "m1", chats = ChatsUpdate("tc4", listOf(gone))))

        assertEquals(emptyList(), store.conversations())
        assertNull(store.messages("c1"))
        assertEquals(emptyList(), store.pendingDeletes())
    }

    @Test
    fun aDeleteOfAChatOfThePhoneIsToBeSentWhetherOrNotAnAnswerCameForIt() {
        say("p1", ChatRole.USER, "No answer came", FIRST_QUESTION)
        say("p2", ChatRole.USER, "Sent", FIRST_QUESTION)
        store.markSent("p2", 1)

        store.deletePhoneConversations("p1")
        store.deletePhoneConversations("p2")

        assertEquals(emptyList(), store.conversations())
        assertEquals(emptyList(), store.chatsToSend())
        // A push whose answer was lost may have made `p1` on the computer, so it is told of both.
        assertEquals(listOf("p1" to DELETED_AT, "p2" to DELETED_AT), store.pendingDeletes().map { it.id to it.time })
        assertNull(store.pendingChat("p2"))
        store.deleteTaken("p1")
        store.deleteTaken("p2")
        assertEquals(emptyList(), store.pendingDeletes())
    }

    @Test
    fun aDeleteOfAChatOfTheComputerIsToBeSentToo() {
        sync(listed("c1"))

        store.deletePhoneConversations("c1")

        assertEquals(emptyList(), store.conversations())
        assertEquals(listOf("c1"), store.pendingDeletes().map { it.id })
        // Nothing the list says brings it back while the computer has not taken the delete.
        store.applySync(CopyUpdate("A", "2026-12-01T10:04:00Z", "m1", chats = ChatsUpdate("tc5", listOf(listed("c1")))))
        assertEquals(emptyList(), store.conversations())
        assertEquals(listOf("c1"), store.pendingDeletes().map { it.id })
    }

    @Test
    fun aDeleteMadeWhileATurnIsBeingSentIsStillToBeSent() {
        say("p1", ChatRole.USER, "Mine", FIRST_QUESTION)
        store.deletePhoneConversations("p1")
        assertEquals(listOf("p1"), store.pendingDeletes().map { it.id })

        // The computer took the push that was on its way when the person deleted the chat.
        store.markSent("p1", 1)

        assertEquals(listOf("p1"), store.pendingDeletes().map { it.id })
        assertEquals(emptyList(), store.conversations())
        assertEquals(emptyList(), store.chatsToSend())
    }

    @Test
    fun aDeleteMadeWhileAPushIsForkedDeletesTheForkToo() {
        sync(listed("c1"))
        say("c1", ChatRole.USER, "More", SECOND_QUESTION)
        store.deletePhoneConversations("c1")

        // The computer put the turn in the fork `f1`, which the person never saw: the delete is told of it as well.
        store.moveToFork("c1", "f1", 1)

        assertEquals(emptyList(), store.conversations())
        assertEquals(listOf("c1", "f1"), store.pendingDeletes().map { it.id })
        assertNull(store.messages("f1"))
        // Nothing the computer lists brings either chat back before it has taken the deletes.
        val chats = ChatsUpdate("tc7", listOf(listed("c1"), listed("f1", CONTINUED_ORIGIN)))
        store.applySync(CopyUpdate("A", "2026-12-01T10:06:00Z", "m1", chats = chats))
        assertEquals(emptyList(), store.conversations())
    }

    @Test
    fun aChatThatWasDeletedCannotBeWrittenTo() {
        say("p1", ChatRole.USER, "Mine", FIRST_QUESTION)
        store.deletePhoneConversations("p1")

        val failed = runCatching { say("p1", ChatRole.ASSISTANT, "Late", FIRST_ANSWER) }
        assertTrue(failed.isFailure)
        assertEquals(emptyList(), store.conversations())
    }

    @Test
    fun deleteAllRemovesTheChatsOfThePhoneAndKeepsTheChatsOfTheComputer() {
        sync(listed("c1"))
        say("p1", ChatRole.USER, "Mine", FIRST_QUESTION)

        store.deletePhoneConversations(DELETE_ALL_CONVERSATIONS)

        assertEquals(listOf("c1"), store.conversations().map { it.id })
    }

    @Test
    fun deletingEverythingEmptiesThePhoneAndKeepsTheDeletesTheComputerHasNotTaken() {
        sync(listed("c1"))
        say("p1", ChatRole.USER, "Mine", FIRST_QUESTION)
        store.markSent("p1", 1)

        store.deleteEverything()

        assertEquals(emptyList(), store.conversations())
        assertNull(store.messages("c1"))
        assertNull(store.messages("p1"))
        assertEquals(emptyList(), store.chatsToSend())
        // The chat of the phone is on the computer, so the delete is still to be sent and the chat does not come back.
        assertEquals(listOf("p1"), store.pendingDeletes().map { it.id })
        store.adoptComputer("A")
        val chats = ChatsUpdate("tc6", listOf(listed("p1", PHONE_ORIGIN)))
        store.applySync(CopyUpdate("A", "2026-12-01T10:05:00Z", "m1", chats = chats))
        assertEquals(emptyList(), store.conversations())
    }

    @Test
    fun aPhoneChatTheComputerDoesNotKnowIsSentAgainFromItsStart() {
        say("p1", ChatRole.USER, "Mine", FIRST_QUESTION)
        say("p1", ChatRole.ASSISTANT, "Yours", FIRST_ANSWER)
        store.markSent("p1", 2)
        assertNull(store.pendingChat("p1"))

        store.resendFromStart("p1")

        assertEquals(listOf("Mine", "Yours"), store.pendingChat("p1")?.turns?.map { it.text })
        assertNull(store.pendingChat("p1")?.seen)
    }

    @Test
    fun aTurnThatIsTooLongIsSplitInTheCopyIntoTurnsThatFollowEachOther() {
        say("p1", ChatRole.USER, "Long", FIRST_QUESTION)
        say("p1", ChatRole.ASSISTANT, "Short", FIRST_ANSWER)
        val parts =
            listOf(
                PendingTurn(ChatRole.USER, FIRST_QUESTION, "Lo"),
                PendingTurn(ChatRole.USER, SPLIT_TIME, "ng"),
            )

        store.replacePending("p1", 0, 1, parts)

        assertEquals(listOf("Lo", "ng", "Short"), texts("p1"))
        assertEquals(listOf(FIRST_QUESTION, SPLIT_TIME, FIRST_ANSWER), store.pendingChat("p1")?.turns?.map { it.time })
    }

    private companion object {
        const val FIRST_QUESTION = "2026-12-01T09:00:00Z"
        const val FIRST_ANSWER = "2026-12-01T09:00:05Z"
        const val SPLIT_TIME = "2026-12-01T09:00:00.001Z"
        const val SECOND_QUESTION = "2026-12-01T09:10:00Z"
        const val THIRD_QUESTION = "2026-12-01T09:20:00Z"
        const val DELETED_AT = "2026-12-01T09:30:00Z"
    }
}
