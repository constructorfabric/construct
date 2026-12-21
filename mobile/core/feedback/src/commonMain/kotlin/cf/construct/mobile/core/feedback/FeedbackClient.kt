package cf.construct.mobile.core.feedback

import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.countCharacters
import cf.construct.mobile.core.model.takeCharacters
import io.ktor.client.HttpClient
import io.ktor.client.request.post
import io.ktor.client.request.setBody
import io.ktor.client.statement.bodyAsText
import io.ktor.http.ContentType
import io.ktor.http.contentType
import io.ktor.http.isSuccess
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put
import kotlin.io.encoding.Base64
import kotlin.io.encoding.ExperimentalEncodingApi

private const val SEND_PATH = "/feedback/v1/feedback"
private const val ERROR_BODY_CHARS = 200
internal const val MAX_TEXT_CHARS = 10_000
internal const val MAX_NAME_CHARS = 200
internal const val MAX_SCREENSHOT_BYTES = 10 * 1024 * 1024
internal const val MAX_FIELD_CHARS = 200
private val EMAIL = Regex("""^[^\s@]+@[^\s@]+\.[^\s@]+$""")

/** Whether [email] looks like an address: something, an `@`, a domain with a dot, no spaces. */
fun looksLikeEmail(email: String): Boolean = EMAIL.matches(email.trim())

@Suppress("MagicNumber")
private val PNG_SIGNATURE = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)

/**
 * What the person sends: [text], the optional PNG [screenshot], and [liked] (true a like, false a dislike, null
 * neither). [email] is where the person may be contacted, only when they agreed to it. [appVersion], [system] and
 * [page] say where the feedback was written: the app's version and build, the system and its version, and the page.
 */
class Feedback(
    val text: String,
    val liked: Boolean? = null,
    val screenshot: ByteArray? = null,
    val email: String? = null,
    val appVersion: String? = null,
    val system: String? = null,
    val page: String? = null,
)

/**
 * Sends a [Feedback] to the feedback service at [address], a build-time value; the source is always `phone`. A phone
 * blocks plain http (see the README), so a build for a real phone gives an `https` address.
 *
 * The contract for the screens that send feedback: they make one client with [create] and keep it for the app's
 * lifetime, never closing it, because [http] holds the engine and its connection pools. [create] is the way in from
 * Swift too, which cannot build a Ktor client.
 *
 * Limits, counted as the service counts them, in Unicode characters and bytes: the text is not blank unless the
 * feedback is a like or a dislike (then an empty text is sent as it is), has no null
 * character and is at most 10000 characters; a screenshot is a PNG of at most 10 MiB; an email looks like an address.
 * A feedback that breaks one comes back as [Outcome.Failed] and nothing is sent. The name, the app's version, the
 * system and the page are cut to 200 characters without splitting one; a blank one is left out.
 */
class FeedbackClient(
    private val address: String,
    private val http: HttpClient,
) {
    companion object {
        /** A client with the Ktor engine of the platform (OkHttp on Android, Darwin on the iPhone). */
        fun create(address: String): FeedbackClient = FeedbackClient(address, HttpClient())
    }

    /** The JSON the service takes. [name] is the person's name, or the name of the device. */
    @OptIn(ExperimentalEncodingApi::class)
    internal fun body(
        feedback: Feedback,
        name: String,
    ): String =
        buildJsonObject {
            put("text", feedback.text)
            put("liked", feedback.liked?.let(::JsonPrimitive) ?: JsonNull)
            put("name", cleanName(name))
            put("source", "phone")
            feedback.screenshot?.let { put("screenshot", Base64.encode(it)) }
            feedback.email
                ?.trim()
                ?.takeIf { it.isNotEmpty() }
                ?.let { put("email", it) }
            putField("app_version", feedback.appVersion)
            putField("system", feedback.system)
            putField("page", feedback.page)
        }.toString()

    private fun JsonObjectBuilder.putField(
        key: String,
        value: String?,
    ) {
        val clean = value?.replace("\u0000", "")?.trim()?.takeCharacters(MAX_FIELD_CHARS)
        if (!clean.isNullOrEmpty()) put(key, clean)
    }

    private fun cleanName(name: String): String = name.replace("\u0000", "").trim().takeCharacters(MAX_NAME_CHARS)

    private fun refusal(feedback: Feedback): String? =
        when {
            feedback.text.isBlank() && feedback.liked == null -> "the text is empty"
            feedback.text.countCharacters() > MAX_TEXT_CHARS -> "the text is too long"
            feedback.text.contains('\u0000') -> "the text has a null character"
            feedback.email != null && !looksLikeEmail(feedback.email) -> "the email is not an address"
            feedback.screenshot == null -> null
            feedback.screenshot.size > MAX_SCREENSHOT_BYTES -> "the screenshot is too big"
            !feedback.screenshot.startsWith(PNG_SIGNATURE) -> "the screenshot is not a PNG"
            else -> null
        }

    /** Posts the feedback. A refused or unreachable service is a [Outcome.Failed], never a throw. */
    suspend fun send(
        feedback: Feedback,
        name: String,
    ): Outcome<Unit> {
        val base = address.trim().trimEnd('/')
        val refused =
            if (!base.startsWith("https://") &&
                !base.startsWith("http://")
            ) {
                "no feedback address"
            } else {
                refusal(feedback)
            }
        return if (refused != null) Outcome.Failed(refused) else post(base + SEND_PATH, feedback, name)
    }

    private suspend fun post(
        url: String,
        feedback: Feedback,
        name: String,
    ): Outcome<Unit> =
        try {
            val response =
                http.post(url) {
                    contentType(ContentType.Application.Json)
                    setBody(body(feedback, name))
                }
            if (response.status.isSuccess()) {
                Outcome.Ok(Unit)
            } else {
                Outcome.Failed("${response.status.value}: ${reason(response.bodyAsText())}")
            }
        } catch (e: CancellationException) {
            throw e
        } catch (
            @Suppress("TooGenericExceptionCaught") e: Exception,
        ) {
            Outcome.Failed(e.message ?: "could not reach the feedback service")
        }
}

/**
 * Why the service refused. Its answer is a problem document: the reasons are in `context.field_violations`, each a
 * `field` and a `description`; any other body is cut and shown as it is.
 */
internal fun reason(body: String): String {
    val violations =
        runCatching {
            val context = (Json.parseToJsonElement(body) as? JsonObject)?.get("context") as? JsonObject
            (context?.get("field_violations") as? JsonArray).orEmpty().mapNotNull { item ->
                val fields = item as? JsonObject ?: return@mapNotNull null
                val description = (fields["description"] as? JsonPrimitive)?.contentOrNull ?: return@mapNotNull null
                val field = (fields["field"] as? JsonPrimitive)?.contentOrNull
                if (field.isNullOrEmpty()) description else "$field: $description"
            }
        }.getOrDefault(emptyList())
    return (if (violations.isEmpty()) body else violations.joinToString("; ")).take(ERROR_BODY_CHARS)
}

private fun ByteArray.startsWith(prefix: ByteArray): Boolean =
    size >= prefix.size && prefix.indices.all { this[it] == prefix[it] }
