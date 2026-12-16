package cf.construct.mobile.android

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.feedback.Feedback
import cf.construct.mobile.core.feedback.FeedbackClient
import cf.construct.mobile.core.feedback.feedbackName
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.valueOrNull
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** What sends a feedback: the shared client in the app, a double in the tests. It returns the reason when not sent. */
internal fun interface FeedbackSender {
    suspend fun send(
        text: String,
        liked: Boolean?,
        screenshot: ByteArray?,
    ): String?
}

/** The shared client, with the name in the linked profile, else [deviceName]. */
internal class ClientFeedbackSender(
    private val client: FeedbackClient,
    private val construct: Construct,
    private val deviceName: () -> String,
) : FeedbackSender {
    override suspend fun send(
        text: String,
        liked: Boolean?,
        screenshot: ByteArray?,
    ): String? {
        val facts = construct.memoryFacts.first().valueOrNull()
        val result = client.send(Feedback(text, liked, screenshot), facts.feedbackName(deviceName()))
        return (result as? Outcome.Failed)?.error?.let(::say)
    }

    internal companion object {
        /** What the person reads: a refusal as it is, a failure to reach the service as one line. */
        fun say(reason: String): String {
            val line = reason.lineSequence().firstOrNull().orEmpty()
            return if (line.isEmpty() || line.startsWith("Exception") || line.contains("java.")) {
                "the service could not be reached. Check the connection and try again."
            } else {
                line
            }
        }
    }
}

/** Where a feedback is: being written, on its way, sent, or not sent for a reason. */
internal sealed interface FeedbackPhase {
    data object Editing : FeedbackPhase

    data object Sending : FeedbackPhase

    data object Sent : FeedbackPhase

    data class Failed(
        val reason: String,
    ) : FeedbackPhase
}

/** What the sheet shows. The screenshot is attached until the person removes it. */
internal data class FeedbackForm(
    val text: String = "",
    val liked: Boolean? = null,
    val screenshot: ByteArray? = null,
    val phase: FeedbackPhase = FeedbackPhase.Editing,
) {
    val sending get() = phase == FeedbackPhase.Sending

    /** The service takes no feedback without a text, so a like or dislike goes with one. */
    val canSend get() = !sending && text.isNotBlank()
}

/** The sheet's state: the text, the like or dislike, the screenshot and the send. */
internal class FeedbackDraft(
    private val sender: FeedbackSender,
    screenshot: ByteArray?,
    private val scope: CoroutineScope,
) {
    private val mutable = MutableStateFlow(FeedbackForm(screenshot = screenshot))
    val form: StateFlow<FeedbackForm> = mutable

    fun changeText(text: String) = mutable.update { it.copy(text = text) }

    fun removeScreenshot() = mutable.update { it.copy(screenshot = null) }

    /** Likes, or dislikes, or takes the choice back when the same one is chosen again. */
    fun choose(like: Boolean) = mutable.update { it.copy(liked = if (it.liked == like) null else like) }

    /** Sends in the draft's own scope, so a turn of the screen that drops the sheet does not cancel it. */
    fun send() {
        val now = mutable.value
        if (!now.canSend) return
        mutable.update { it.copy(phase = FeedbackPhase.Sending) }
        scope.launch {
            val reason = sender.send(now.text.trim(), now.liked, now.screenshot)
            mutable.update { it.copy(phase = reason?.let(FeedbackPhase::Failed) ?: FeedbackPhase.Sent) }
        }
    }
}
