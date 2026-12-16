package cf.construct.mobile.core.model

import kotlin.test.Test
import kotlin.test.assertEquals

class CharactersTest {
    private val emoji = "\uD83D\uDE00"

    @Test
    fun aSurrogatePairIsOneCharacter() {
        assertEquals(3, "a${emoji}b".countCharacters())
        assertEquals(0, "".countCharacters())
    }

    @Test
    fun theCutNeverSplitsAPair() {
        assertEquals("a", "a${emoji}b".takeCharacters(1))
        assertEquals("a$emoji", "a${emoji}b".takeCharacters(2))
        assertEquals("a${emoji}b", "a${emoji}b".takeCharacters(3))
        assertEquals("a${emoji}b", "a${emoji}b".takeCharacters(10))
        assertEquals("", "a".takeCharacters(0))
    }
}
