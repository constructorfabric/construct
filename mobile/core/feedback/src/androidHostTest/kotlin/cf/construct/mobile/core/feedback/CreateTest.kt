package cf.construct.mobile.core.feedback

import kotlin.test.Test
import kotlin.test.assertNotNull

/** `create` relies on Ktor finding the one engine linked into the platform (OkHttp here, Darwin on the iPhone). */
class CreateTest {
    @Test
    fun theAndroidEngineIsFound() {
        assertNotNull(FeedbackClient.create("https://feedback.example.test"))
    }
}
