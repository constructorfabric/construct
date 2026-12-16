package cf.construct.mobile.core.model

import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals

class IdentityNameTest {
    private fun fact(
        kind: String,
        value: JsonElement,
    ) = MemoryFact("1", kind, "name", value, storedAt = "2026-01-01T00:00:00Z")

    private fun named(name: String) = JsonObject(mapOf("name" to JsonPrimitive(name)))

    private fun facts(vararg facts: MemoryFact) = MemoryFacts(facts.toList(), version = 1)

    @Test
    fun isTheTrimmedNameOfTheIdentity() {
        assertEquals("Ada Lovelace", facts(fact("identity", named(" Ada Lovelace "))).identityName())
    }

    @Test
    fun isTheFirstIdentityThatHasAName() {
        val noName = fact("identity", JsonObject(mapOf("title" to JsonPrimitive("Designer"))))
        val blank = fact("identity", named("  "))
        assertEquals("Priya Shah", facts(noName, blank, fact("identity", named("Priya Shah"))).identityName())
    }

    @Test
    fun isEmptyWithoutOne() {
        assertEquals("", facts().identityName())
        // Only an identity is the person, and only an object's string `name` is a name.
        assertEquals("", facts(fact("project", named("Construct"))).identityName())
        assertEquals("", facts(fact("identity", JsonPrimitive("Ada"))).identityName())
        assertEquals("", facts(fact("identity", JsonObject(mapOf("name" to JsonPrimitive(7))))).identityName())
    }
}
