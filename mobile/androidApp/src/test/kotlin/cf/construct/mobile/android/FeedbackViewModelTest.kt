package cf.construct.mobile.android

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import kotlin.test.AfterTest
import kotlin.test.BeforeTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

class FeedbackViewModelTest {
    private val dispatcher = StandardTestDispatcher()
    private val sender = FeedbackSender { _, _, _ -> null }

    @BeforeTest
    fun mainIsTheTestDispatcher() = Dispatchers.setMain(dispatcher)

    @AfterTest
    fun mainIsTheSystemsAgain() = Dispatchers.resetMain()

    @Test
    fun aShakeOnGlasshouseDrawsNothingAndOpensNothing() =
        runTest(dispatcher) {
            val model = FeedbackViewModel(sender, dispatcher)
            var captured = false
            model.onShake(Page.Glasshouse) {
                captured = true
                Capture { byteArrayOf(1) }
            }
            advanceUntilIdle()
            assertNull(model.draft.value)
            assertEquals(false, captured)
        }

    @Test
    fun aShakeOnEveryOtherPageOpensTheSheet() =
        runTest(dispatcher) {
            for (page in listOf(Page.Chat, Page.Tracker, Page.Memory, Page.Settings)) {
                val model = FeedbackViewModel(sender, dispatcher)
                model.onShake(page) { null }
                advanceUntilIdle()
                assertTrue(model.draft.value != null, page.name)
            }
        }

    @Test
    fun aShakeOpensTheSheetWithTheScreenshotAndASecondShakeKeepsIt() =
        runTest(dispatcher) {
            val model = FeedbackViewModel(sender, dispatcher)
            val png = byteArrayOf(1, 2, 3)
            model.onShake(Page.Memory) { Capture { png } }
            advanceUntilIdle()
            assertTrue(
                model.draft.value
                    ?.form
                    ?.value
                    ?.screenshot
                    .contentEquals(png),
            )
            val open = model.draft.value
            open?.changeText("typed")
            model.onShake(Page.Memory) { Capture { byteArrayOf(9) } }
            advanceUntilIdle()
            assertTrue(model.draft.value === open)
            model.close()
            assertNull(model.draft.value)
        }

    @Test
    fun aPageThatCannotBeDrawnStillOpensTheSheetWithoutAScreenshot() =
        runTest(dispatcher) {
            val model = FeedbackViewModel(sender, dispatcher)
            model.onShake(Page.Chat) { null }
            advanceUntilIdle()
            assertNull(
                model.draft.value
                    ?.form
                    ?.value
                    ?.screenshot,
            )
            assertTrue(model.draft.value != null)
        }

    @Test
    fun aSecondShakeWhileTheFirstScreenshotIsBeingEncodedDrawsOnceAndOpensOneSheet() =
        runTest(dispatcher) {
            val model = FeedbackViewModel(sender, dispatcher)
            var drawn = 0
            val capture = {
                drawn++
                Capture { byteArrayOf(1) }
            }
            model.onShake(Page.Chat, capture)
            // The encode has not run yet: the test dispatcher holds it.
            model.onShake(Page.Chat, capture)
            advanceUntilIdle()
            assertEquals(1, drawn)
            assertTrue(model.draft.value != null)
        }

    @Test
    fun theSendOutlivesTheSheetThatStartedIt() =
        runTest(dispatcher) {
            val release = CompletableDeferred<Unit>()
            val model =
                FeedbackViewModel({ _, _, _ ->
                    release.await()
                    null
                }, dispatcher)
            model.onShake(Page.Chat) { null }
            advanceUntilIdle()
            val draft = model.draft.value!!
            draft.changeText("hello")
            draft.send()
            advanceUntilIdle()
            assertEquals(FeedbackPhase.Sending, draft.form.value.phase)
            // The sheet is gone: the draft, in the view model, still finishes.
            model.close()
            assertNull(model.draft.value)
            release.complete(Unit)
            advanceUntilIdle()
            assertEquals(FeedbackPhase.Sent, draft.form.value.phase)
        }
}
