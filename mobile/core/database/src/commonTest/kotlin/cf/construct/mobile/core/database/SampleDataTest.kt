package cf.construct.mobile.core.database

import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.model.ConversationOrigin
import cf.construct.mobile.core.model.MemoryFacts
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class SampleDataTest {
    private val store = CopyStore(newInMemoryDriver())

    @Test
    fun anEmptyCopyGetsTheSeededFacts() {
        assertTrue(store.seedWithSampleData())

        assertEquals(
            MemoryFacts(
                FakeConstruct.seededFacts,
                FakeConstruct.FACTS_VERSION,
                FakeConstruct.seededLinks,
                FakeConstruct.seededLearned,
            ),
            store.facts(),
        )
    }

    @Test
    fun aCopyThatHasAProfileIsLeftAsItIs() {
        store.saveFacts(MemoryFacts(emptyList(), 7L))

        assertFalse(store.seedWithSampleData())

        assertEquals(MemoryFacts(emptyList(), 7L), store.facts())
    }

    @Test
    fun theExampleMemoryReplacesTheSeededProfile() {
        store.seedWithSampleData()

        store.useExampleMemory()

        val example = FakeConstruct.exampleProfile()
        val copy = store.facts()
        assertEquals(example.version, copy.version)
        assertEquals(example.facts.map { it.factId }.toSet(), copy.facts.map { it.factId }.toSet())
        assertEquals(example.links.size, copy.links.size)
        assertEquals(example.learned.toSet(), copy.learned.toSet())
    }

    @Test
    fun theExampleMemoryMakesTheNextSyncReadTheComputersProfileAgain() {
        store.adoptComputer("A")
        store.applySync(
            CopyUpdate(
                "A",
                "2026-11-03T10:00:00Z",
                "m1",
                types = listOf(store.factsOf(FactsUpdate("tf1", FakeConstruct.seededFacts))),
            ),
        )

        store.useExampleMemory()

        // With no token kept, the next sync takes the computer's profile again rather than keep the example.
        assertNull(store.syncRecord().factsToken)
    }

    @Test
    fun seedingTwiceChangesNothing() {
        store.seedWithSampleData()

        assertFalse(store.seedWithSampleData())

        assertEquals(FakeConstruct.seededFacts, store.facts().facts)
    }

    @Test
    fun theContinuableSampleChatsAreAChatOfTheComputerAndAForkOfIt() {
        store.seedWithSampleData()
        store.seedSampleContinuableChats()

        val chats = store.conversations().associateBy { it.id }
        assertEquals(ConversationOrigin.COMPUTER, chats.getValue(SAMPLE_COMPUTER_CHAT).origin)
        val fork = chats.getValue(SAMPLE_CONTINUED_CHAT)
        assertEquals(ConversationOrigin.CONTINUED, fork.origin)
        assertEquals("Pack for the trip", fork.title)
        assertEquals(3, store.messages(fork.id)?.size)
        assertTrue(listOf(SAMPLE_COMPUTER_CHAT, SAMPLE_CONTINUED_CHAT).all { store.hasTimes(it) })
    }

    @Test
    fun theChatOfTheComputerCanBeSeededWithoutItsFork() {
        store.seedWithSampleData()
        store.seedSampleContinuableChats(withFork = false)

        val origins = store.conversations().associate { it.id to it.origin }
        assertEquals(ConversationOrigin.COMPUTER, origins.getValue(SAMPLE_COMPUTER_CHAT))
        assertFalse(SAMPLE_CONTINUED_CHAT in origins)
    }

    @Test
    fun theContinuableSampleChatsHaveTheIdsTheChatCoreAccepts() {
        // The core refuses a conversation whose id is not a lower-case, hyphenated UUID.
        val uuid = Regex("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")

        assertTrue(listOf(SAMPLE_COMPUTER_CHAT, SAMPLE_CONTINUED_CHAT).all { uuid.matches(it) })
    }
}
