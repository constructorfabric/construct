package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerLink
import cf.construct.mobile.core.model.StepKind
import cf.construct.mobile.core.model.SuggestionStep
import cf.construct.mobile.core.model.SuggestionSteps
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** What a run has done is asked of the computer, in as many answers as it takes, and is in no other request. */
class ComputerStepsTest {
    private val computer = FakeComputer().also { it.format = 7 }
    private val reader = ComputerSteps(computer)

    private fun step(
        number: Int,
        kind: String = "tool",
        text: String = "step $number",
    ) = buildJsonObject {
        put("seq", number)
        put("kind", kind)
        put("text", text)
    }

    private fun running(steps: List<JsonObject>) {
        computer.steps["a"] = FakeComputer.FakeSteps("session-1", steps)
    }

    @Test
    fun theStepsAfterTheOneThePhoneHasAreAsked() =
        runTest {
            running(listOf(step(1, "text", "I read the thread."), step(2), step(3, "reply", "")))

            assertEquals(
                SuggestionSteps(
                    running = true,
                    session = "session-1",
                    last = 3,
                    entries =
                        listOf(
                            SuggestionStep(2, StepKind.TOOL, "step 2"),
                            SuggestionStep(3, StepKind.REPLY),
                        ),
                ),
                reader.steps("a", 1),
            )
            val request = computer.requests.single()
            assertEquals(setOf("cmd", "id", "after"), request.keys)
            assertEquals(JsonPrimitive("a"), request["id"])
            assertEquals(JsonPrimitive(1), request["after"])
        }

    @Test
    fun answersThatHoldAPartAreReadToTheEnd() =
        runTest {
            running(List(5) { step(it + 1) })

            val steps = reader.steps("a", 0)

            assertEquals(listOf(1, 2, 3, 4, 5), steps?.entries?.map { it.number })
            assertEquals(listOf(0, 2, 4), computer.requests.map { it.number("after") })
        }

    @Test
    fun whatIsNotAStepThePhoneKnowsIsLeftOut() =
        runTest {
            running(listOf(step(1), step(2, "picture"), JsonObject(step(3) - "text"), step(4)))

            val steps = reader.steps("a", 0)

            assertEquals(listOf(1, 4), steps?.entries?.map { it.number })
        }

    @Test
    fun aRunThatEndedSaysSo() =
        runTest {
            computer.steps["a"] = FakeComputer.FakeSteps("session-1", listOf(step(1)), running = false)

            assertEquals(false, reader.steps("a", 0)?.running)
        }

    @Test
    fun aComputerThatCannotTellGivesNothing() =
        runTest {
            running(listOf(step(1)))
            computer.failing = setOf("sync-suggestion-steps")
            assertNull(reader.steps("a", 0))

            computer.failing = emptySet()
            computer.erasing = true
            assertNull(reader.steps("a", 0))

            computer.erasing = false
            computer.lostAfter = 0
            assertNull(reader.steps("a", 0))

            computer.lostAfter = null
            computer.missed = ComputerLink.Unreachable
            assertNull(reader.steps("a", 0))
        }
}
