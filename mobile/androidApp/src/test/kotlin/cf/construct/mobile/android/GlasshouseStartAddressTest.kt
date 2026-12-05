package cf.construct.mobile.android

import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals

/** The Glasshouse page opens the page of the test stand when no build says otherwise. */
class GlasshouseStartAddressTest {
    @Test
    fun theDefaultOfTheBuildIsTheTestStand() {
        val default =
            File("../gradle.properties")
                .readLines()
                .single { it.startsWith("constructGlasshouseStartAddress=") }
                .substringAfter("=")

        assertEquals("https://studio-test.cfabric.org/", default)
    }
}
