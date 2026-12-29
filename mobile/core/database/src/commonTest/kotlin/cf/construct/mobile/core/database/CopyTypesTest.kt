package cf.construct.mobile.core.database

import cf.construct.mobile.core.construct.SuggestionSample
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull

private const val TYPE = "gts.cf.construct.core.synced.v1~cf.construct.test.note.v1~"

/** What a type of the sync writes goes into the copy with the rest of a sync, and its token goes with the copy. */
class CopyTypesTest {
    private val store = CopyStore(newInMemoryDriver()).also { it.adoptComputer("A") }

    private fun update(
        computer: String = "A",
        format: Int = FORMAT_TYPES,
        write: () -> Unit = {},
    ): CopyUpdate {
        val types = listOf(TypeUpdate(TYPE, "one", write))
        return CopyUpdate(computer, "2026-12-29T10:00:00Z", null, types = types, format = format)
    }

    @Test
    fun theTokenIsKeptWithWhatTheTypeWrote() {
        store.applySync(update { store.replaceSuggestions(SuggestionSample.all) })
        assertEquals("one", store.typeToken(TYPE))
        assertEquals(SuggestionSample.all, store.suggestions())
    }

    @Test
    fun aWriteThatFailsLeavesTheCopyAndTheTokenAsTheyWere() {
        assertFailsWith<IllegalStateException> {
            store.applySync(
                update {
                    store.replaceSuggestions(SuggestionSample.all)
                    error("full")
                },
            )
        }
        assertNull(store.typeToken(TYPE))
        assertEquals(emptyList(), store.suggestions())
    }

    @Test
    fun aResetAnotherComputerAndAnEmptyCopyForgetTheTokens() {
        val forget =
            listOf({ store.reset("marker") }, { store.adoptComputer("B") }, { store.deleteEverything() }, {
                store.removeComputerCopy()
            })
        for (forgets in forget) {
            store.adoptComputer("A")
            store.applySync(update())
            assertEquals("one", store.typeToken(TYPE))
            forgets()
            assertNull(store.typeToken(TYPE))
        }
    }

    @Test
    fun aComputerThatWentBackToAnOlderFormatIsReadAgainOnceItIsNewerOnceMore() {
        store.applySync(update())
        store.applySync(CopyUpdate("A", "t", null, format = FORMAT_TYPES - 1))
        assertNull(store.typeToken(TYPE))
    }
}
