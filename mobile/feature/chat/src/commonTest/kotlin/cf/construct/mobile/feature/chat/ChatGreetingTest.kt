package cf.construct.mobile.feature.chat

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.keys.FakeModelSettingsStore
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.Outcome
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals

@OptIn(ExperimentalCoroutinesApi::class)
class ChatGreetingTest {
    @Test
    fun theGreetingFollowsThePartOfTheDay() {
        assertEquals("Good evening", greeting(0, ""))
        assertEquals("Good evening", greeting(4, ""))
        assertEquals("Good morning", greeting(5, ""))
        assertEquals("Good morning", greeting(11, ""))
        assertEquals("Good afternoon", greeting(12, ""))
        assertEquals("Good afternoon", greeting(17, ""))
        assertEquals("Good evening", greeting(18, ""))
        assertEquals("Good evening", greeting(23, ""))
    }

    @Test
    fun theGreetingNamesThePersonWhenTheProfileHasAName() {
        assertEquals("Good morning, Priya", greeting(9, "Priya"))
        assertEquals("Good morning", greeting(9, "  "))
    }

    @Test
    fun theNameIsTheFirstWordOfTheIdentityName() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope))

            assertEquals("Priya", holder.state.value.name)
        }

    @Test
    fun aProfileWithoutAnIdentityNameLeavesTheNameEmpty() {
        val noName = MemoryFacts(emptyList(), null)
        val project = fact("p1", "project", buildJsonObject { put("name", "Construct") })
        val textOnly = fact("t1", "identity", JsonPrimitive("Priya Shah"))
        val blank = fact("t2", "identity", buildJsonObject { put("name", "  ") })

        assertEquals("", noName.firstName())
        assertEquals("", MemoryFacts(listOf(project, textOnly, blank), 1L).firstName())
    }

    @Test
    fun theNameComesFromTheFirstIdentityThatHasOne() {
        val blank = fact("t1", "identity", buildJsonObject { put("title", "Designer") })
        val named = fact("t2", "identity", buildJsonObject { put("name", "Priya Shah") })

        assertEquals("Priya", MemoryFacts(listOf(blank, named), 1L).firstName())
    }

    @Test
    fun theNameFollowsTheProfileAndASyncThatFailsKeepsIt() =
        runTest {
            val fake = FakeConstruct(backgroundScope)
            val profile = MutableStateFlow<Outcome<MemoryFacts>>(Outcome.Ok(MemoryFacts(emptyList(), null)))
            val construct =
                object : Construct by fake {
                    override val memoryFacts: Flow<Outcome<MemoryFacts>> = profile
                }
            val holder = holder(construct)
            assertEquals("", holder.state.value.name)

            profile.value = Outcome.Ok(MemoryFacts(FakeConstruct.seededFacts, 1L))
            runCurrent()
            assertEquals("Priya", holder.state.value.name)

            profile.value = Outcome.Failed("unreadable")
            runCurrent()
            assertEquals("Priya", holder.state.value.name)

            profile.value = Outcome.Ok(MemoryFacts(emptyList(), null))
            runCurrent()
            assertEquals("", holder.state.value.name)
        }

    private fun fact(
        id: String,
        kind: String,
        value: kotlinx.serialization.json.JsonElement,
    ) = MemoryFact(id, kind, kind, value, "2026-01-01T08:00:00Z")

    private fun TestScope.holder(construct: Construct): ChatHolder =
        ChatHolder(construct, FakeModelSettingsStore(), backgroundScope, StandardTestDispatcher(testScheduler)).also {
            runCurrent()
        }
}
