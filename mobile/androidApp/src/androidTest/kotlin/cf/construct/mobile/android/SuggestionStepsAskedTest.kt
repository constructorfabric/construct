package cf.construct.mobile.android

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.lifecycle.Lifecycle
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.construct.StepsReader
import cf.construct.mobile.core.construct.SuggestionSample
import cf.construct.mobile.core.model.SuggestionSteps
import cf.construct.mobile.feature.suggestions.STEPS_INTERVAL_MILLIS
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Rule
import java.util.concurrent.atomic.AtomicInteger
import kotlin.test.Test
import kotlin.test.assertEquals

/** The computer is asked for the steps of a run only while the page with its card is what the person sees. */
class SuggestionStepsAskedTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val asked = AtomicInteger()
    private val reader =
        object : StepsReader {
            override suspend fun steps(
                id: String,
                after: Int,
            ): SuggestionSteps {
                asked.incrementAndGet()
                return SuggestionSample.steps
            }
        }

    @After
    fun stop() = scope.cancel()

    @Test
    fun nothingIsAskedOnAnotherTabOrWithTheAppBehindAnother() {
        lateinit var model: SuggestionsViewModel
        compose.runOnUiThread { model = SuggestionsViewModel(FakeConstruct(scope), reader) }
        var onChat by mutableStateOf(true)
        lateinit var page: SuggestionsPage
        compose.setContent { page = rememberSuggestionsPage(model, onChat, inHistory = false) }
        compose.runOnIdle { page.show() }
        compose.waitUntil(WAIT_MS) {
            model.holder.state.value.read
        }
        compose.runOnIdle { model.holder.open(SuggestionSample.inProgress.id) }
        waitForMore()

        compose.runOnIdle { onChat = false }
        assertNothingIsAsked()
        compose.runOnIdle { onChat = true }
        waitForMore()

        compose.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        assertNothingIsAsked()
        compose.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        waitForMore()
    }

    private fun waitForMore() {
        val before = asked.get()
        compose.waitUntil(WAIT_MS) { asked.get() > before }
    }

    private fun assertNothingIsAsked() {
        // The page is drawn again for what changed; a question on its way may still end.
        compose.waitForIdle()
        Thread.sleep(SETTLE_MS)
        val before = asked.get()
        Thread.sleep(2 * STEPS_INTERVAL_MILLIS)
        assertEquals(before, asked.get())
    }

    private companion object {
        const val WAIT_MS = 10_000L
        const val SETTLE_MS = 500L
    }
}
