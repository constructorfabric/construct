package cf.construct.mobile.core.chat

import app.cash.sqldelight.db.SqlDriver
import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.PhoneConstruct
import cf.construct.mobile.core.database.SAMPLE_COMPUTER_CHAT
import cf.construct.mobile.core.database.SAMPLE_CONTINUED_CHAT
import cf.construct.mobile.core.database.seedSampleContinuableChats
import cf.construct.mobile.core.keys.FakeModelSettingsStore
import cf.construct.mobile.core.model.ChatEvent
import cf.construct.mobile.core.model.ChatInput
import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.ConversationOrigin
import cf.construct.mobile.core.model.ConversationSummary
import cf.construct.mobile.core.model.Outcome
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertTrue

/** The phone's Construct, SQLite and the native core against a local fake provider. */
abstract class PhoneConstructTestCases {
    abstract val fakes: Fakes

    private lateinit var copy: CopyStore

    abstract fun openCopy(): SqlDriver

    open fun closeCopy(driver: SqlDriver) = driver.close()

    @Test
    fun streamsChangesToTheProfileAndKeepsThePartialAnswer() =
        withCopy { chat, sql, settings ->
            sql(
                "INSERT INTO thing VALUES ('f1', 'identity', 'name', '\"Ada\"', '2026-01-01T00:00:00Z', NULL, NULL, 0)",
            )
            val partial = Reply.Stream(delta("partial"), holdOpen = true)
            fakes.start(listOf(complete, complete, complete, partial)).use { provider ->
                settings.saveProvider(provider.baseUrl, "local-model", FAKE_API_KEY)
                chat.events { events ->
                    val id = answer(chat, events, "", "one")
                    answer(chat, events, id, "two")
                    sql("UPDATE thing SET value_json = '\"Lin\"' WHERE thing_id = 'f1'")
                    answer(chat, events, id, "three")
                    assertEquals(Outcome.Ok(Unit), chat.sendMessage(ChatInput(id, "four")))
                    assertEquals(ChatEvent.Start(id), events.receive())
                    assertEquals(ChatEvent.Delta("partial"), events.receive())
                    chat.stopAnswer()
                    assertEquals(ChatEvent.Done(stopped = true), events.receive())

                    val messages = assertIs<Outcome.Ok<List<ChatMessage>>>(chat.getConversation(id)).value
                    assertEquals(
                        listOf(
                            "one",
                            "first second",
                            "two",
                            "first second",
                            "three",
                            "first second",
                            "four",
                            "partial",
                        ),
                        messages.map { it.text },
                    )
                    assertEquals(ChatRole.ASSISTANT, messages.last().role)
                    val bodies = provider.requests.map { it.body }
                    assertEquals(List(4) { "Bearer fake-key" }, provider.requests.map { it.authorization })
                    assertEquals(listOf(1, 1, 2, 2), bodies.map(::recallCount))
                    assertGolden(bodies.first())
                    assertTrue(bodies[0].contains("identity.name: Ada"))
                    assertTrue(bodies[2].contains("identity.name: Lin"))
                    assertEquals(Outcome.Ok(Unit), chat.deleteConversation(id))
                    assertIs<Outcome.Failed>(chat.getConversation(id))
                }
            }
        }

    @Test
    fun aStalledCollectorDoesNotKeepTheCompletedAnswerBusy() =
        withCopy { chat, _, settings ->
            fakes.start(listOf(complete)).use { provider ->
                settings.saveProvider(provider.baseUrl, "local-model", FAKE_API_KEY)
                coroutineScope {
                    val started = CompletableDeferred<String>()
                    val collector =
                        launch(start = CoroutineStart.UNDISPATCHED) {
                            chat.chatEvents.collect { event ->
                                if (event is ChatEvent.Start) {
                                    started.complete(event.conversation)
                                    CompletableDeferred<Unit>().await()
                                }
                            }
                        }
                    try {
                        assertEquals(Outcome.Ok(Unit), chat.sendMessage(ChatInput("", "one")))
                        val id = started.await()
                        var deletion = chat.deleteConversation(id)
                        while (deletion == Outcome.Failed("busy")) {
                            delay(10)
                            deletion = chat.deleteConversation(id)
                        }
                        assertEquals(Outcome.Ok(Unit), deletion)
                        assertIs<Outcome.Failed>(chat.getConversation(id))
                    } finally {
                        collector.cancel()
                    }
                }
            }
        }

    @Test
    fun aFullEventQueueDeliversOneOverflowErrorAndAcceptsAnotherSend() =
        withCopy { chat, _, settings ->
            val overflowing = Reply.Stream(delta("piece").repeat(128), holdOpen = true)
            fakes.start(listOf(overflowing, complete)).use { provider ->
                settings.saveProvider(provider.baseUrl, "local-model", FAKE_API_KEY)
                val started = CompletableDeferred<String>()
                val resume = CompletableDeferred<Unit>()
                chat.events(beforeForward = {
                    if (it is ChatEvent.Start && started.complete(it.conversation)) resume.await()
                }) { events ->
                    assertEquals(Outcome.Ok(Unit), chat.sendMessage(ChatInput("", "one")))
                    val id = started.await()
                    // The native core saves the partial answer when the full queue stops the stream.
                    while (assertIs<Outcome.Ok<List<ChatMessage>>>(chat.getConversation(id)).value.last().role !=
                        ChatRole.ASSISTANT
                    ) {
                        delay(10)
                    }
                    resume.complete(Unit)
                    assertEquals(ChatEvent.Start(id), events.receive())
                    var delivered = 0
                    var next = events.receive()
                    while (next == ChatEvent.Delta("piece")) {
                        delivered++
                        next = events.receive()
                    }
                    // The actor can take the start and one delta off the queue before it blocks.
                    assertTrue(delivered in 62..64, "delivered $delivered deltas")
                    assertEquals(ChatEvent.Error("the chat event stream fell behind"), next)

                    // The next event must be the next turn's start, with no duplicate error or done.
                    assertEquals(id, answer(chat, events, id, "two"))
                    assertEquals(2, provider.requests.size)
                }
            }
        }

    @Test
    fun aChatOfTheComputerAnswersOnThePhoneFromItsCopiedHistory() =
        withCopy { chat, sql, settings ->
            COMPUTER_CHAT.forEach(sql)
            fakes.start(listOf(complete, complete)).use { provider ->
                settings.saveProvider(provider.baseUrl, "local-model", FAKE_API_KEY)
                chat.events { events ->
                    assertEquals(COMPUTER_ID, answer(chat, events, COMPUTER_ID, "Hi"))

                    // The model got what the computer's chat said, then the phone's turn, with the phone's own key and
                    // no tool of the computer's (the lines of tools it ran are not sent). The one tool offered is
                    // the system's own `recall_facts`.
                    val body = provider.requests.single().body
                    val said = setOf("Kept", "Looked up a note", "Hi")
                    val lines = requestLines(body).filter { it.second in said }
                    assertEquals(listOf("user" to "Kept", "user" to "Hi"), lines)
                    assertEquals(listOf("recall_facts"), offeredTools(body))
                    assertEquals(listOf("Bearer fake-key"), provider.requests.map { it.authorization })
                    // The chat stays the computer's; the phone's turn and answer follow its lines and are
                    // still to be sent.
                    val messages = assertIs<Outcome.Ok<List<ChatMessage>>>(chat.getConversation(COMPUTER_ID)).value
                    assertEquals(listOf("Kept", "Looked up a note", "Hi", "first second"), messages.map { it.text })
                    val summary =
                        assertIs<Outcome.Ok<List<ConversationSummary>>>(chat.listConversations()).value.single()
                    assertEquals(ConversationOrigin.COMPUTER, summary.origin)
                    val pending = checkNotNull(copy.pendingChat(COMPUTER_ID))
                    assertEquals("2026-01-01T00:00:05Z", pending.seen)
                    assertEquals(listOf(ChatRole.USER, ChatRole.ASSISTANT), pending.turns.map { it.role })
                    assertEquals(listOf("Hi", "first second"), pending.turns.map { it.text })

                    // The next turn is sent after the first two, and the model has all of them.
                    assertEquals(COMPUTER_ID, answer(chat, events, COMPUTER_ID, "Again"))
                    val again = requestLines(provider.requests.last().body)
                    val turns = listOf("Kept", "Hi", "first second", "Again")
                    assertEquals(
                        listOf("user" to "Kept", "user" to "Hi", "assistant" to "first second", "user" to "Again"),
                        again.filter { it.second in turns },
                    )
                    val sent = checkNotNull(copy.pendingChat(COMPUTER_ID))
                    assertEquals("2026-01-01T00:00:05Z", sent.seen)
                    assertEquals(listOf("Hi", "first second", "Again", "first second"), sent.turns.map { it.text })
                }
            }
        }

    @Test
    fun aChatOfTheComputerWhoseLinesHaveNoTimeYetIsContinuedOnlyAfterTheNextCopy() =
        withCopy { chat, sql, settings ->
            sql("INSERT INTO conversation(id, title, time, sent) VALUES ('old', 'Desktop', '2026-01-01T00:00:00Z', 1)")
            sql("INSERT INTO message(conversation_id, position, role, text) VALUES ('old', 0, 'USER', 'Kept')")
            fakes.start(listOf(complete)).use { provider ->
                settings.saveProvider(provider.baseUrl, "local-model", FAKE_API_KEY)
                val refused = chat.sendMessage(ChatInput("old", "Hi"))
                assertEquals(Outcome.Failed("this conversation is still being copied from the computer"), refused)
                assertEquals(emptyList(), provider.requests)
                assertEquals(
                    listOf("Kept"),
                    assertIs<Outcome.Ok<List<ChatMessage>>>(chat.getConversation("old")).value.map { it.text },
                )
            }
        }

    @Test
    fun theSampleChatOfTheComputerAndItsForkAreContinuedOnThePhone() =
        withCopy { chat, _, settings ->
            copy.seedSampleContinuableChats()
            fakes.start(listOf(complete, complete)).use { provider ->
                settings.saveProvider(provider.baseUrl, "local-model", FAKE_API_KEY)
                chat.events { events ->
                    for (id in listOf(SAMPLE_COMPUTER_CHAT, SAMPLE_CONTINUED_CHAT)) {
                        assertEquals(id, answer(chat, events, id, "And the shoes?"))
                    }

                    val origins = copy.conversations().associate { it.id to it.origin }
                    assertEquals(ConversationOrigin.COMPUTER, origins.getValue(SAMPLE_COMPUTER_CHAT))
                    assertEquals(ConversationOrigin.CONTINUED, origins.getValue(SAMPLE_CONTINUED_CHAT))
                    val fork = assertIs<Outcome.Ok<List<ChatMessage>>>(chat.getConversation(SAMPLE_CONTINUED_CHAT))
                    assertEquals(
                        listOf(
                            "Pack for the trip",
                            "Start with the passport and the charger.",
                            "Add the rain jacket",
                            "And the shoes?",
                            "first second",
                        ),
                        fork.value.map { it.text },
                    )
                }
            }
        }

    @Test
    fun deletingAChatOfTheComputerHidesItAndKeepsTheDeleteToSend() =
        withCopy { chat, sql, _ ->
            COMPUTER_CHAT.forEach(sql)

            assertEquals(Outcome.Ok(Unit), chat.deleteConversation(COMPUTER_ID))

            assertEquals(Outcome.Ok(emptyList()), chat.listConversations())
            assertIs<Outcome.Failed>(chat.getConversation(COMPUTER_ID))
            assertEquals(listOf(COMPUTER_ID), copy.pendingDeletes().map { it.id })
            assertEquals(Outcome.Failed("no such conversation"), chat.sendMessage(ChatInput(COMPUTER_ID, "Hi")))
        }

    @Test
    fun deleteAllRemovesTheChatsStartedOnThePhoneAndKeepsTheChatsOfTheComputer() =
        withCopy { chat, sql, settings ->
            COMPUTER_CHAT.forEach(sql)
            fakes.start(listOf(complete, complete)).use { provider ->
                settings.saveProvider(provider.baseUrl, "local-model", FAKE_API_KEY)
                chat.events { events ->
                    val first = answer(chat, events, "", "one")
                    val second = answer(chat, events, "", "two")
                    val summaries = assertIs<Outcome.Ok<List<ConversationSummary>>>(chat.listConversations()).value
                    assertEquals(listOf(first, second).toSet(), summaries.take(2).map { it.id }.toSet())
                    assertEquals(
                        listOf(ConversationOrigin.PHONE, ConversationOrigin.PHONE),
                        summaries.take(2).map { it.origin },
                    )
                    assertEquals(ConversationOrigin.COMPUTER, summaries.last().origin)
                    assertEquals("first second", summaries.first().preview)
                    assertEquals(Outcome.Ok(Unit), chat.deleteConversation("all"))
                    assertIs<Outcome.Failed>(chat.getConversation(first))
                    assertIs<Outcome.Failed>(chat.getConversation(second))
                    // Neither chat is known to be on the computer, and a push whose answer was lost may have put it
                    // there, so the computer is told of both.
                    assertEquals(setOf(first, second), copy.pendingDeletes().map { it.id }.toSet())
                }
            }
            val kept = listOf(ChatMessage(ChatRole.USER, "Kept"), ChatMessage(ChatRole.TOOL, "Looked up a note"))
            assertEquals(Outcome.Ok(kept), chat.getConversation(COMPUTER_ID))
            val remaining = assertIs<Outcome.Ok<List<ConversationSummary>>>(chat.listConversations()).value
            assertEquals(listOf(COMPUTER_ID), remaining.map { it.id })
            assertEquals("Kept", remaining.single().preview)
        }

    @Test
    fun deletingEverythingEmptiesThePhoneAndKeepsTheDeleteOfEveryChatOfThePhone() =
        withCopy { chat, sql, settings ->
            COMPUTER_CHAT.forEach(sql)
            fakes.start(listOf(complete, complete)).use { provider ->
                settings.saveProvider(provider.baseUrl, "local-model", FAKE_API_KEY)
                chat.events { events ->
                    val sent = answer(chat, events, "", "one")
                    val unsent = answer(chat, events, "", "two")
                    // The computer took the first of the phone's chats; no answer came for the second.
                    copy.markSent(sent, 2)

                    assertIs<Outcome.Ok<*>>(chat.eraseEverything())

                    assertEquals(Outcome.Ok(emptyList()), chat.listConversations())
                    assertIs<Outcome.Failed>(chat.getConversation(COMPUTER_ID))
                    assertIs<Outcome.Failed>(chat.getConversation(sent))
                    assertIs<Outcome.Failed>(chat.getConversation(unsent))
                    assertEquals(emptyList(), copy.chatsToSend())
                    assertEquals(setOf(sent, unsent), copy.pendingDeletes().map { it.id }.toSet())
                }
            }
        }

    @Test
    fun givesPlainProviderFailuresThroughTheEventFlow() =
        withCopy { chat, _, settings ->
            chat.events { events ->
                assertEquals(Outcome.Failed("no model is set"), chat.sendMessage(ChatInput("", "Hello")))

                settings.saveProvider(fakes.closedAddress(), "local-model", FAKE_API_KEY)
                assertEquals(Outcome.Ok(Unit), chat.sendMessage(ChatInput("", "Hello")))
                assertIs<ChatEvent.Start>(events.receive())
                assertEquals(ChatEvent.Error("unreachable"), events.receive())

                val tooLong = Reply.Status(400, """{"error":{"code":"context_length_exceeded"}}""")
                fakes.start(listOf(Reply.Status(401, "{}"), Reply.Status(404, "{}"), tooLong)).use { provider ->
                    settings.saveProvider(provider.baseUrl, "local-model", FAKE_API_KEY)
                    for (reason in listOf("key refused", "model not found", "too long")) {
                        assertEquals(Outcome.Ok(Unit), chat.sendMessage(ChatInput("", "Hello")))
                        assertIs<ChatEvent.Start>(events.receive())
                        assertEquals(ChatEvent.Error(reason), events.receive())
                    }
                }
            }
        }

    @Test
    fun givesTheFirstResponseDeadlineAsATimeout() =
        withCopy(timeoutMillis = 75_000) { chat, _, settings ->
            fakes.start(listOf(Reply.Hang)).use { provider ->
                settings.saveProvider(provider.baseUrl, "local-model", FAKE_API_KEY)
                chat.events { events ->
                    assertEquals(Outcome.Ok(Unit), chat.sendMessage(ChatInput("", "Hello")))
                    assertIs<ChatEvent.Start>(events.receive())
                    assertEquals(ChatEvent.Error("timeout"), events.receive())
                }
            }
        }

    @Test
    fun refusesAnOversizedTurnBeforeWritingItOrCallingTheProvider() =
        withCopy { chat, _, settings ->
            fakes.start(listOf(complete)).use { provider ->
                settings.saveProvider(provider.baseUrl, "local-model", FAKE_API_KEY)
                chat.events { events ->
                    val huge = "é".repeat(524_288)
                    assertEquals(Outcome.Ok(Unit), chat.sendMessage(ChatInput("", huge)))
                    assertEquals(ChatEvent.Error("request too large"), events.receive())
                    assertEquals(Outcome.Ok(emptyList()), chat.listConversations())
                    val id = answer(chat, events, "", "one")
                    assertEquals(1, provider.requests.size)
                    assertEquals(Outcome.Ok(Unit), chat.deleteConversation(id))
                }
            }
        }

    private fun withCopy(
        timeoutMillis: Long = 30_000,
        block: suspend (Construct, (String) -> Unit, FakeModelSettingsStore) -> Unit,
    ) = runBlocking {
        val driver = openCopy()
        val settings = FakeModelSettingsStore()
        copy = CopyStore(driver)
        val chat = PhoneConstruct(copy, settings, Dispatchers.Default)
        try {
            withTimeout(timeoutMillis) {
                block(chat, { driver.execute(null, it, 0) }, settings)
            }
        } finally {
            chat.eraseEverything()
            closeCopy(driver)
        }
    }

    private suspend fun Construct.events(
        beforeForward: suspend (ChatEvent) -> Unit = {},
        block: suspend (Channel<ChatEvent>) -> Unit,
    ) = coroutineScope {
        val channel = Channel<ChatEvent>(Channel.UNLIMITED)
        val collector =
            launch(start = CoroutineStart.UNDISPATCHED) {
                chatEvents.collect {
                    beforeForward(it)
                    channel.send(it)
                }
            }
        try {
            block(channel)
        } finally {
            collector.cancel()
            channel.close()
        }
    }

    private suspend fun answer(
        chat: Construct,
        events: Channel<ChatEvent>,
        id: String,
        text: String,
    ): String {
        assertEquals(Outcome.Ok(Unit), chat.sendMessage(ChatInput(id, text)))
        val first = events.receive()
        val start = assertIs<ChatEvent.Start>(first, "the answer began with $first")
        assertEquals(ChatEvent.Delta("first"), events.receive())
        assertEquals(ChatEvent.Delta(" second"), events.receive())
        assertEquals(ChatEvent.Done(stopped = false), events.receive())
        return start.conversation
    }

    /** The role and the text of each plain message of a request to the provider, in the order they are sent. */
    private fun requestLines(body: String): List<Pair<String, String>> =
        Json.parseToJsonElement(body).jsonObject.getValue("messages").jsonArray.mapNotNull { message ->
            val line = message.jsonObject
            val text = (line["content"] as? JsonPrimitive)?.takeIf { it.isString }?.content
            text?.let { line.getValue("role").jsonPrimitive.content to it }
        }

    /** The names of the tools a request to the provider offers. */
    private fun offeredTools(body: String): List<String> {
        val request = Json.parseToJsonElement(body).jsonObject
        val tools = request["tools"]?.jsonArray.orEmpty()
        return tools.map { tool ->
            val function = tool.jsonObject.getValue("function").jsonObject
            function.getValue("name").jsonPrimitive.content
        }
    }

    private fun recallCount(body: String): Int =
        Json.parseToJsonElement(body).jsonObject.getValue("messages").jsonArray.sumOf { message ->
            message.jsonObject["tool_calls"]?.jsonArray.orEmpty().count {
                val function = it.jsonObject.getValue("function").jsonObject
                function.getValue("name").jsonPrimitive.content == "recall_facts"
            }
        }

    private fun assertGolden(body: String) {
        val messages =
            Json
                .parseToJsonElement(body)
                .jsonObject
                .getValue("messages")
                .jsonArray
        val recall =
            messages
                .last()
                .jsonObject
                .getValue("tool_call_id")
                .jsonPrimitive.content
        assertTrue(Regex("call_[0-9a-f]{32}").matches(recall))
        val fixture = fixtureText("chat-core/tests/golden/phone-live.json").trimEnd('\n')
        assertEquals(fixture.replace("call_golden_recall", recall), body)
    }
}

private const val FAKE_API_KEY = "fake-key"

/** The id of a chat of the computer: the chat core answers in an existing chat only by an id like the computer's. */
private const val COMPUTER_ID = "c1b2f6a4-1c61-4d6e-8f0a-5a1e5f0b9c01"

/** A chat as the computer's copy holds it: two lines with their times, and the computer holds both. */
private val COMPUTER_CHAT =
    listOf(
        "INSERT INTO conversation(id, title, time, sent) " +
            "VALUES ('$COMPUTER_ID', 'Desktop', '2026-01-01T00:00:05Z', 2)",
        "INSERT INTO message VALUES ('$COMPUTER_ID', 0, 'USER', 'Kept', '2026-01-01T00:00:00Z')",
        "INSERT INTO message VALUES ('$COMPUTER_ID', 1, 'TOOL', 'Looked up a note', '2026-01-01T00:00:05Z')",
    )

private val complete =
    Reply.Stream(
        delta("first") + delta(" second") +
            "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
    )

private fun delta(text: String): String = "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"$text\"}}]}\n\n"

private inline fun FakeProvider.use(block: (FakeProvider) -> Unit) {
    try {
        block(this)
    } finally {
        close()
    }
}
