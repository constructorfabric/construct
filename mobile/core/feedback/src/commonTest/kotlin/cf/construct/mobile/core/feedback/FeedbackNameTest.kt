package cf.construct.mobile.core.feedback

import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals

class FeedbackNameTest {
    private val ada =
        MemoryFact(
            "1",
            "identity",
            "name",
            JsonObject(mapOf("name" to JsonPrimitive("Ada Lovelace"))),
            "2026-01-01T00:00:00Z",
        )

    @Test
    fun usesTheIdentityNameElseTheGivenDeviceName() {
        assertEquals("Ada Lovelace", MemoryFacts(listOf(ada), 1).feedbackName("Pixel"))
        assertEquals("Pixel", MemoryFacts(emptyList(), null).feedbackName("Pixel"))
        assertEquals("Pixel", null.feedbackName("Pixel"))
    }
}
