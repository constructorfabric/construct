package cf.construct.mobile.android

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class FeedbackDraftTest {
    private val scope = TestScope(UnconfinedTestDispatcher())

    private class Recording(
        private val reason: String? = null,
    ) : FeedbackSender {
        var sent: Triple<String, Boolean?, ByteArray?>? = null

        override suspend fun send(
            text: String,
            liked: Boolean?,
            screenshot: ByteArray?,
        ): String? {
            sent = Triple(text, liked, screenshot)
            return reason
        }
    }

    @Test
    fun theScreenshotIsAttachedAsItIsUntilRemoved() {
        val png = byteArrayOf(1, 2)
        val draft = FeedbackDraft(Recording(), png, scope)
        assertTrue(
            draft.form.value.screenshot
                .contentEquals(png),
        )
        draft.removeScreenshot()
        assertNull(draft.form.value.screenshot)
    }

    @Test
    fun nothingIsSentWithoutATextAndALikeIsNoText() =
        runTest {
            val sender = Recording()
            val draft = FeedbackDraft(sender, null, scope)
            draft.choose(true)
            draft.changeText("   ")
            assertFalse(draft.form.value.canSend)
            draft.send()
            assertNull(sender.sent)
        }

    @Test
    fun theSameChoiceTwiceTakesItBack() {
        val draft = FeedbackDraft(Recording(), null, scope)
        draft.choose(false)
        assertEquals(false, draft.form.value.liked)
        draft.choose(false)
        assertNull(draft.form.value.liked)
        draft.choose(true)
        draft.choose(false)
        assertEquals(false, draft.form.value.liked)
    }

    @Test
    fun aSentFeedbackCarriesTheTrimmedTextTheLikeAndTheScreenshot() =
        runTest {
            val sender = Recording()
            val png = byteArrayOf(7)
            val draft = FeedbackDraft(sender, png, scope)
            draft.changeText("  Great app \n")
            draft.choose(true)
            draft.send()
            assertEquals("Great app", sender.sent?.first)
            assertEquals(true, sender.sent?.second)
            assertTrue(sender.sent?.third.contentEquals(png))
            assertEquals(FeedbackPhase.Sent, draft.form.value.phase)
        }

    @Test
    fun aRefusalIsShownAndTheTextIsKeptToTryAgain() =
        runTest {
            val draft = FeedbackDraft(Recording("the text is too long"), null, scope)
            draft.changeText("hello")
            draft.send()
            assertEquals(FeedbackPhase.Failed("the text is too long"), draft.form.value.phase)
            assertEquals("hello", draft.form.value.text)
            assertTrue(draft.form.value.canSend)
        }

    @Test
    fun aFailureToReachTheServiceIsOneLineThePersonCanActOn() {
        val say = ClientFeedbackSender.Companion::say
        assertEquals("the text is empty", say("the text is empty"))
        assertTrue(say("java.net.UnknownHostException: x").startsWith("the service could not be reached"))
        assertTrue(say("").startsWith("the service could not be reached"))
    }

    @Test
    fun aSecondSendWhileOneIsOnItsWayPostsNothing() {
        val release = CompletableDeferred<Unit>()
        var calls = 0
        val draft =
            FeedbackDraft(
                { _, _, _ ->
                    calls++
                    release.await()
                    null
                },
                null,
                scope,
            )
        draft.changeText("hello")
        draft.send()
        draft.send()
        assertEquals(1, calls)
        assertTrue(draft.form.value.sending)
        release.complete(Unit)
        assertEquals(FeedbackPhase.Sent, draft.form.value.phase)
    }
}
