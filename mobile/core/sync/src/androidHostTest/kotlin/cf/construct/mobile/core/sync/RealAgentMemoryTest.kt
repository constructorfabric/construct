package cf.construct.mobile.core.sync

import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.model.MemoryLearned
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import org.junit.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** The Memory of the computer on the phone, with the agent's own test program (see [RealAgentTest]). */
class RealAgentMemoryTest : RealAgentTest() {
    /** Three things, a link with a field between two of them, and two tools that taught the first. */
    private fun linked(name: String) =
        data(name).apply {
            facts = listOf("p1", "p2", "p3").map { MadeUpData.fact(it) }
            details =
                Json
                    .parseToJsonElement(
                        """
                        {"p1": {
                          "neighbours": [{"link": "part_of", "neighbours": [
                            {"direction": "out", "fields": {"since": "2026"}, "node": {"fact_id": "p2"}},
                            {"direction": "out", "fields": {}, "node": {"fact_id": "gone"}}]}],
                          "learned_from": [{"tool": "claude", "count": 3}, {"tool": "codex", "count": 1}]}}
                        """,
                    ).jsonObject
            write()
        }

    private fun CopyStore.held() = facts().let { Triple(it.facts, it.links, it.learned) }

    @Test
    fun theLinkedProfileIsTheSameByItsTypesAndByTheCommandOfAnOlderComputer() {
        val data = linked("a")
        pair(start("a", data))
        engine = SyncEngine(older(counting(phone)), copy)
        assertEquals(SyncResult.Done, sync())
        assertTrue("sync-facts" in asked && asked.none { it in MEMORY_TYPES })
        val byTheCommand = copy.held()

        // The computer is updated: the token is the same, so nothing is read again.
        engine = SyncEngine(counting(phone), copy)
        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertTrue(asked.none { it in MEMORY_TYPES || it == "sync-facts" }, "$asked")

        copy.adoptComputer("another")
        assertEquals(0, copy.facts().facts.size)
        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf(THING_TYPE, LINK_TYPE, LEARNED_TYPE), asked.filter { it in MEMORY_TYPES })
        assertTrue("sync-facts" !in asked)

        val (things, links, learned) = copy.held()
        assertEquals(byTheCommand, copy.held())
        assertEquals(listOf("p1", "p2", "p3"), things.map { it.factId })
        val link = links.single()
        assertEquals(listOf("p1", "part_of", "p2"), listOf(link.from, link.link, link.to))
        assertEquals(JsonPrimitive("2026"), link.fields.jsonObject["since"])
        assertEquals(listOf(MemoryLearned("p1", "claude", 3), MemoryLearned("p1", "codex", 1)), learned)
    }

    @Test
    fun aThingThatIsGoneOnTheComputerLeavesThePhoneWithItsLinks() {
        val data = linked("a")
        pair(start("a", data))
        sync()
        data.facts = data.facts.filter { it["fact_id"] != JsonPrimitive("p2") }
        data.write()
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("p1", "p3"), copy.facts().facts.map { it.factId })
        assertEquals(emptyList(), copy.facts().links)
        asked.clear()
        assertEquals(SyncResult.Done, sync())
        assertEquals(listOf("sync-check"), asked)
    }
}
