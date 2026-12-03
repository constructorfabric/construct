package cf.construct.mobile.feature.chat

import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class ThreadRowsTest {
    private val question = ChatMessage(ChatRole.USER, "Show my time")
    private val answer = ChatMessage(ChatRole.ASSISTANT, "Here it is.")

    private fun tool(line: String) = ChatMessage(ChatRole.TOOL, line)

    @Test
    fun toolLinesInARowAreOneRowAndALoneLineAndTheMessagesStayAsTheyAre() {
        val messages =
            listOf(
                question,
                tool("Grep time tracker"),
                tool("Read week.md"),
                tool("LS reports"),
                answer,
                tool("Read notes.txt"),
                answer,
                tool("Read a.md"),
                tool("Read b.md"),
            )
        assertEquals(
            listOf(
                ThreadRow.Message(0, question),
                ThreadRow.Tools(1, 3, listOf("Grep time tracker", "Read week.md", "LS reports")),
                ThreadRow.Message(4, answer),
                ThreadRow.Message(5, tool("Read notes.txt")),
                ThreadRow.Message(6, answer),
                ThreadRow.Tools(7, 8, listOf("Read a.md", "Read b.md")),
            ),
            threadRows(messages),
        )
    }

    @Test
    fun aRunMovesOnlyWhileTheRunningAnswerIsOnIt() {
        val onTheRun = listOf(question, tool("Read a.md"), tool("Read b.md"))
        val run = threadRows(onTheRun).last()
        assertTrue(isMoving(run, onTheRun, answering = true))
        assertFalse(isMoving(run, onTheRun, answering = false))
        // The answer has gone on to its text, or the next question was sent: the run is still.
        for (after in listOf(onTheRun + answer, onTheRun + answer + question)) {
            assertFalse(isMoving(threadRows(after)[1], after, answering = true), "$after")
        }
    }
}
