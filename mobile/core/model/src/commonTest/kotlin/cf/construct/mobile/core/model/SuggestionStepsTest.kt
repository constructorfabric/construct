package cf.construct.mobile.core.model

import kotlin.test.Test
import kotlin.test.assertEquals

class SuggestionStepsTest {
    private fun steps(
        session: String,
        numbers: IntRange,
        running: Boolean = true,
    ) = SuggestionSteps(running, session, numbers.last, numbers.map { SuggestionStep(it, StepKind.TOOL, "step $it") })

    private val SuggestionSteps.numbers get() = entries.map { it.number }

    @Test
    fun whatCameLaterFollowsWhatIsHeldAndNothingIsHeldTwice() {
        val all = steps("s", 1..3).then(steps("s", 3..5, running = false))

        assertEquals(listOf(1, 2, 3, 4, 5), all.numbers)
        assertEquals(5, all.last)
        assertEquals(false, all.running)
    }

    @Test
    fun anAnswerWithNothingNewKeepsWhatIsHeld() {
        val same = steps("s", 1..3).then(SuggestionSteps(running = true, session = "s", last = 3))

        assertEquals(listOf(1, 2, 3), same.numbers)
    }

    @Test
    fun anotherRunStartsOver() {
        assertEquals(listOf(4, 5), steps("s", 1..3).then(steps("t", 4..5)).numbers)
        // The computer kept nothing of what it told before: its numbers began again.
        assertEquals(listOf(1), steps("s", 1..3).then(steps("s", 1..1)).numbers)
    }

    @Test
    fun theOldestGoWhenThereAreMoreThanAreHeld() {
        val all = steps("s", 1..MAX_STEPS).then(steps("s", MAX_STEPS + 1..MAX_STEPS + 2))

        assertEquals(MAX_STEPS, all.entries.size)
        assertEquals(3, all.numbers.first())
    }
}
