package cf.construct.mobile.core.feedback

import cf.construct.mobile.core.model.Outcome
import io.ktor.client.HttpClient
import io.ktor.client.engine.mock.MockEngine
import io.ktor.client.engine.mock.respond
import io.ktor.client.engine.mock.respondError
import io.ktor.client.engine.mock.toByteArray
import io.ktor.client.request.HttpRequestData
import io.ktor.http.HttpHeaders
import io.ktor.http.HttpMethod
import io.ktor.http.HttpStatusCode
import io.ktor.http.headersOf
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.io.encoding.Base64
import kotlin.io.encoding.ExperimentalEncodingApi
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue

@OptIn(ExperimentalEncodingApi::class)
class FeedbackClientTest {
    private val png = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3)

    private class Sent(
        val request: HttpRequestData,
        val body: JsonObject,
    )

    private suspend fun sendWith(
        feedback: Feedback,
        answer: HttpStatusCode = HttpStatusCode.Created,
        answerBody: String = """{"id":"5f0c7f0e-7d7b-4a0e-9f3e-0b1c2d3e4f50"}""",
        address: String = "https://feedback.example.test/",
    ): Pair<Outcome<Unit>, Sent?> {
        var sent: Sent? = null
        val engine =
            MockEngine { request ->
                val text = request.body.toByteArray().decodeToString()
                sent = Sent(request, Json.parseToJsonElement(text).jsonObject)
                respond(answerBody, answer, headersOf(HttpHeaders.ContentType, "application/json"))
            }
        val client = FeedbackClient(address, HttpClient(engine))
        return client.send(feedback, "Ada") to sent
    }

    @Test
    fun postsTheTextWithoutAScreenshot() =
        runTest {
            val (outcome, sent) = sendWith(Feedback("Love the app"))
            assertEquals(Outcome.Ok(Unit), outcome)
            val request = sent!!.request
            assertEquals(HttpMethod.Post, request.method)
            assertEquals("https://feedback.example.test/feedback/v1/feedback", request.url.toString())
            assertTrue(
                request.body.contentType
                    .toString()
                    .startsWith("application/json"),
            )
            val body = sent.body
            assertEquals("Love the app", body["text"]!!.jsonPrimitive.content)
            assertEquals("Ada", body["name"]!!.jsonPrimitive.content)
            assertEquals("phone", body["source"]!!.jsonPrimitive.content)
            assertEquals(JsonNull, body["liked"])
            assertNull(body["screenshot"])
        }

    @Test
    fun aLikeOrADislikeIsSentWithAnEmptyTextAndNothingIsSentWithNeither() =
        runTest {
            val (liked, sentLike) = sendWith(Feedback("", liked = true))
            assertEquals(Outcome.Ok(Unit), liked)
            assertEquals("", sentLike!!.body["text"]!!.jsonPrimitive.content)
            assertTrue(sentLike.body["liked"]!!.jsonPrimitive.boolean)
            val (disliked, sentDislike) = sendWith(Feedback(" ", liked = false))
            assertEquals(Outcome.Ok(Unit), disliked)
            assertFalse(sentDislike!!.body["liked"]!!.jsonPrimitive.boolean)
            val (neither, sentNeither) = sendWith(Feedback(" "))
            assertEquals(Outcome.Failed("the text is empty"), neither)
            assertNull(sentNeither)
        }

    @Test
    fun postsTheContactAndWhereTheFeedbackWasWritten() =
        runTest {
            val (outcome, sent) =
                sendWith(
                    Feedback(
                        "Look",
                        email = " ada@example.test ",
                        appVersion = "0.1.1 (261217.1)",
                        system = "iOS 27.2",
                        page = "Settings",
                    ),
                )
            assertEquals(Outcome.Ok(Unit), outcome)
            val body = sent!!.body
            assertEquals("ada@example.test", body["email"]!!.jsonPrimitive.content)
            assertEquals("0.1.1 (261217.1)", body["app_version"]!!.jsonPrimitive.content)
            assertEquals("iOS 27.2", body["system"]!!.jsonPrimitive.content)
            assertEquals("Settings", body["page"]!!.jsonPrimitive.content)
        }

    @Test
    fun leavesOutTheContactAndWhereWhenTheyAreNotGivenOrBlank() =
        runTest {
            val (_, sent) = sendWith(Feedback("Look", appVersion = " ", page = "\u0000"))
            val body = sent!!.body
            assertNull(body["email"])
            assertNull(body["app_version"])
            assertNull(body["system"])
            assertNull(body["page"])
        }

    @Test
    fun refusesAnEmailThatIsNotAnAddressAndSendsNothing() =
        runTest {
            val (outcome, sent) = sendWith(Feedback("Look", email = "ada at example"))
            assertEquals(Outcome.Failed("the email is not an address"), outcome)
            assertNull(sent)
        }

    @Test
    fun anAddressHasAnAtADomainWithADotAndNoSpaces() {
        assertTrue(looksLikeEmail("ada@example.test"))
        assertTrue(looksLikeEmail(" ada@example.test "))
        assertFalse(looksLikeEmail("ada@example"))
        assertFalse(looksLikeEmail("ada example@test.io"))
        assertFalse(looksLikeEmail("@example.test"))
        assertFalse(looksLikeEmail(""))
    }

    @Test
    fun postsTheScreenshotAsBase64() =
        runTest {
            val (outcome, sent) = sendWith(Feedback("Look", screenshot = png))
            assertEquals(Outcome.Ok(Unit), outcome)
            assertEquals(png.toList(), Base64.decode(sent!!.body["screenshot"]!!.jsonPrimitive.content).toList())
        }

    @Test
    fun postsALike() =
        runTest {
            val (_, sent) = sendWith(Feedback("Good", liked = true))
            assertTrue(sent!!.body["liked"]!!.jsonPrimitive.boolean)
        }

    @Test
    fun postsADislike() =
        runTest {
            val (_, sent) = sendWith(Feedback("Bad", liked = false, screenshot = png))
            assertEquals(false, sent!!.body["liked"]!!.jsonPrimitive.boolean)
            assertTrue("screenshot" in sent.body)
        }

    @Test
    fun readsARefusalAsAnError() =
        runTest {
            val refusal =
                """{"title":"Invalid Argument","context":{"field_violations":""" +
                    """[{"field":"text","description":"the text must not be empty","reason":"VALIDATION_ERROR"}]}}"""
            val (outcome, _) = sendWith(Feedback("x"), HttpStatusCode.BadRequest, refusal)
            val failed = assertIs<Outcome.Failed>(outcome)
            assertEquals("400: text: the text must not be empty", failed.error)
        }

    @Test
    fun readsAServerErrorAsAnError() =
        runTest {
            val (outcome, _) = sendWith(Feedback("x"), HttpStatusCode.InternalServerError, "")
            assertTrue(assertIs<Outcome.Failed>(outcome).error.startsWith("500"))
        }

    @Test
    fun readsAnUnreachableServiceAsAnError() =
        runTest {
            val engine = MockEngine { throw IllegalStateException("no route to host") }
            val outcome = FeedbackClient("https://feedback.example.test", HttpClient(engine)).send(Feedback("x"), "Ada")
            assertEquals(Outcome.Failed("no route to host"), outcome)
        }

    @Test
    fun sendsNothingWithoutAnAddress() =
        runTest {
            val engine = MockEngine { respondError(HttpStatusCode.InternalServerError) }
            val outcome = FeedbackClient("", HttpClient(engine)).send(Feedback("x"), "Ada")
            assertIs<Outcome.Failed>(outcome)
            assertTrue(engine.requestHistory.isEmpty())
        }

    private suspend fun refused(case: Feedback): Boolean {
        val engine = MockEngine { respond("""{"id":"x"}""", HttpStatusCode.Created) }
        val outcome = FeedbackClient("https://feedback.example.test", HttpClient(engine)).send(case, "Ada")
        return outcome is Outcome.Failed && engine.requestHistory.isEmpty()
    }

    @Test
    fun refusesWhatTheServiceWouldRefuseAndSendsNothing() =
        runTest {
            assertTrue(refused(Feedback("  ")))
            assertTrue(refused(Feedback("a".repeat(10_001))))
            assertTrue(refused(Feedback("a\u0000b")))
            assertTrue(refused(Feedback("x", screenshot = byteArrayOf(1, 2, 3))))
            assertTrue(refused(Feedback("x", screenshot = png + ByteArray(10 * 1024 * 1024 - png.size + 1))))
        }

    @Test
    fun sendsWhatTheServiceAcceptsAtTheLimits() =
        runTest {
            val emoji = "\uD83D\uDE00"
            assertFalse(refused(Feedback("a".repeat(10_000))))
            // 10000 characters, 20000 UTF-16 units: the service counts characters.
            assertFalse(refused(Feedback(emoji.repeat(10_000))))
            assertTrue(refused(Feedback(emoji.repeat(10_001))))
            assertFalse(refused(Feedback("x", screenshot = png + ByteArray(10 * 1024 * 1024 - png.size))))
        }

    @Test
    fun cutsTheNameToTwoHundredCharactersWithoutSplittingOne() =
        runTest {
            val emoji = "\uD83D\uDE00"
            val engine = MockEngine { respond("""{"id":"x"}""", HttpStatusCode.Created) }
            val client = FeedbackClient("https://feedback.example.test", HttpClient(engine))
            client.send(Feedback("x"), "  " + "n".repeat(199) + emoji + "tail")
            val text =
                engine.requestHistory
                    .single()
                    .body
                    .toByteArray()
                    .decodeToString()
            val name =
                Json
                    .parseToJsonElement(text)
                    .jsonObject["name"]!!
                    .jsonPrimitive.content
            assertEquals("n".repeat(199) + emoji, name)
        }

    @Test
    fun showsABodyThatIsNoProblemDocumentAsItIs() =
        runTest {
            val (outcome, _) = sendWith(Feedback("x"), HttpStatusCode.BadGateway, "bad gateway")
            assertEquals(Outcome.Failed("502: bad gateway"), outcome)
        }

    @Test
    fun dropsANullCharacterFromTheName() =
        runTest {
            val engine = MockEngine { respond("""{"id":"x"}""", HttpStatusCode.Created) }
            FeedbackClient("https://feedback.example.test", HttpClient(engine)).send(Feedback("x"), "Ad\u0000a")
            val text =
                engine.requestHistory
                    .single()
                    .body
                    .toByteArray()
                    .decodeToString()
            assertEquals(
                "Ada",
                Json
                    .parseToJsonElement(text)
                    .jsonObject["name"]!!
                    .jsonPrimitive.content,
            )
        }
}
