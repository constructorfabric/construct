package cf.construct.mobile.feature.chat

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.construct.NO_CHAT_MODEL
import cf.construct.mobile.core.keys.FakeModelSettingsStore
import cf.construct.mobile.core.keys.KEY_NOTE
import cf.construct.mobile.core.model.ChatEvent
import cf.construct.mobile.core.model.ChatInput
import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.ConversationOrigin
import cf.construct.mobile.core.model.ConversationSummary
import cf.construct.mobile.core.model.DELETE_ALL_CONVERSATIONS
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.valueOrNull
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

@OptIn(ExperimentalCoroutinesApi::class)
class ChatHolderTest {
    @Test
    fun stoppingKeepsTheStreamedTextAndRetryUsesTheSameThread() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope, deltaDelayMillis = 100))
            holder.newChat()
            holder.changeDraft("A new question")
            holder.send()
            runCurrent()
            advanceTimeBy(101)
            holder.stop()
            runCurrent()

            val thread = holder.state.value.thread
            assertEquals(ChatReply.Stopped, thread.reply)
            assertEquals(ChatMessage(ChatRole.ASSISTANT, "Here is "), thread.messages.last())
            assertTrue(thread.messages.any { it.role == ChatRole.TOOL })
            assertFalse(holder.state.value.answering)

            holder.retry()
            runCurrent()
            assertEquals(
                thread.id,
                holder.state.value.thread.id,
            )
            assertTrue(holder.state.value.answering)
            val retriedMessage =
                holder.state.value.thread.messages
                    .lastOrNull { it.role == ChatRole.USER }
            assertEquals(ChatMessage(ChatRole.USER, "A new question"), retriedMessage)
            val messages = holder.state.value.thread.messages
            assertEquals(2, messages.count { it.role == ChatRole.USER })
        }

    @Test
    fun theListThatIsOpenShowsWhatASyncChangesWithoutReopeningIt() =
        runTest {
            val fake = FakeConstruct(backgroundScope)
            val changes = MutableSharedFlow<Unit>()
            var listed = fake.listConversations().valueOrNull().orEmpty()
            val construct =
                object : Construct by fake {
                    override val conversationChanges = changes

                    override suspend fun listConversations(): Outcome<List<ConversationSummary>> = Outcome.Ok(listed)
                }
            val holder = holder(construct)
            runCurrent()
            assertEquals(
                listOf("c1", "c2"),
                holder.state.value.conversations
                    .map { it.id },
            )

            // A sync brings a new chat of the computer and removes another.
            listed = listOf(ConversationSummary("c3", "From the computer", "2026-11-09T10:00:00Z"), listed.first())
            changes.emit(Unit)
            runCurrent()

            assertEquals(
                listOf("c3", "c1"),
                holder.state.value.conversations
                    .map { it.id },
            )
        }

    /** A computer that writes in the chat `c1`, which is open on the phone. */
    private class WrittenElsewhere(
        fake: Construct,
    ) : Construct by fake {
        var saved = listOf(ChatMessage(ChatRole.USER, "Plan my week"))
        override val conversationChanges = MutableSharedFlow<Unit>()

        override suspend fun getConversation(conversation: String): Outcome<List<ChatMessage>> = Outcome.Ok(saved)
    }

    private val added = ChatMessage(ChatRole.USER, "Added on the computer")

    private suspend fun TestScope.opened(construct: WrittenElsewhere): ChatHolder {
        val holder = holder(construct)
        runCurrent()
        holder.open(
            holder.state.value.conversations
                .first(),
        )
        runCurrent()
        assertEquals(construct.saved, holder.state.value.thread.messages)
        return holder
    }

    @Test
    fun theChatThatIsOpenShowsWhatASyncAddsToIt() =
        runTest {
            val construct = WrittenElsewhere(FakeConstruct(backgroundScope))
            val holder = opened(construct)
            holder.changeDraft("Half a thought")

            construct.saved += added
            construct.conversationChanges.emit(Unit)
            runCurrent()

            assertEquals(construct.saved, holder.state.value.thread.messages)
            assertEquals("Half a thought", holder.state.value.draft)
        }

    @Test
    fun aSyncTakesNoLineAwayFromTheChatThatIsOpenAndTheListReadsItAsItIs() =
        runTest {
            val construct = WrittenElsewhere(FakeConstruct(backgroundScope))
            val holder = opened(construct)
            val shown = construct.saved
            holder.changeDraft("Half a thought")

            // Both sides wrote: what the phone said is in a chat of its own now, and this one is the computer's.
            construct.saved = listOf(added)
            construct.conversationChanges.emit(Unit)
            runCurrent()
            assertEquals(shown, holder.state.value.thread.messages)

            holder.openHistory()
            holder.open(
                holder.state.value.conversations
                    .first(),
            )
            runCurrent()
            assertEquals(listOf(added), holder.state.value.thread.messages)
            assertEquals("Half a thought", holder.state.value.draft)
            assertFalse(holder.state.value.historyOpen)
        }

    @Test
    fun aSyncChangesNothingInAChatThatIsBeingAnswered() =
        runTest {
            val construct = WrittenElsewhere(FakeConstruct(backgroundScope, deltaDelayMillis = 100))
            val holder = opened(construct)
            holder.send("And Tuesday?")
            runCurrent()
            assertTrue(holder.state.value.answering)
            val shown = holder.state.value.thread.messages

            construct.saved = shown + added
            construct.conversationChanges.emit(Unit)
            runCurrent()

            assertFalse(added in holder.state.value.thread.messages)
        }

    @Test
    fun aMessageItsAnswerAndADeletedChatEachAskForASync() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope, deltaDelayMillis = 100))
            var asked = 0
            holder.onActed = { asked++ }
            holder.newChat()
            holder.send("A new question")
            assertEquals(0, asked, "nothing is saved yet")
            runCurrent()
            assertEquals(1, asked, "the message is saved, the answer still runs")
            assertTrue(holder.state.value.answering)

            holder.stop()
            runCurrent()
            assertFalse(holder.state.value.answering)
            assertEquals(2, asked, "what there is of the answer is saved")

            holder.delete(
                holder.state.value.thread.id,
            )
            runCurrent()
            assertEquals(3, asked)
        }

    @Test
    fun aMessageThatWasNotSavedAsksForNoSync() =
        runTest {
            val fake = FakeConstruct(backgroundScope)
            val construct =
                object : Construct by fake {
                    override suspend fun sendMessage(input: ChatInput): Outcome<Unit> = Outcome.Failed("busy")
                }
            val holder = holder(construct)
            var asked = 0
            holder.onActed = { asked++ }
            holder.send("A new question")
            runCurrent()

            assertEquals(ChatReply.Failed("busy"), holder.state.value.thread.reply)
            assertEquals(0, asked)
        }

    @Test
    fun retryReusesThePersistedUnansweredTurnEvenAfterAToolLine() =
        runTest {
            val fake = FakeConstruct(backgroundScope)
            val events = MutableSharedFlow<ChatEvent>()
            val construct =
                object : Construct by fake {
                    override val chatEvents = events
                    private var sends = 0

                    override suspend fun sendMessage(input: ChatInput): Outcome<Unit> {
                        if (sends++ == 1) return Outcome.Failed("unreachable")
                        events.emit(ChatEvent.Start("phone-chat"))
                        if (sends == 1) {
                            events.emit(ChatEvent.Tool("Looked up a note"))
                            events.emit(ChatEvent.Error("key refused"))
                        } else {
                            events.emit(ChatEvent.Delta("An answer"))
                            events.emit(ChatEvent.Done(stopped = false))
                        }
                        return Outcome.Ok(Unit)
                    }
                }
            val holder = holder(construct)
            holder.newChat()
            holder.send("Hello")
            runCurrent()
            val unanswered = holder.state.value.thread.messages
            assertEquals(listOf(ChatRole.USER, ChatRole.TOOL), unanswered.map { it.role })

            holder.retry()
            runCurrent()
            val failedThread = holder.state.value.thread
            assertEquals(unanswered, failedThread.messages)
            assertEquals(ChatReply.Failed("unreachable"), failedThread.reply)

            holder.retry()
            runCurrent()
            val answeredThread = holder.state.value.thread
            assertEquals(unanswered + ChatMessage(ChatRole.ASSISTANT, "An answer"), answeredThread.messages)
        }

    @Test
    fun retryAfterAnAnswerSaveFailureUsesPersistedHistory() =
        runTest {
            val fake = FakeConstruct(backgroundScope)
            val events = MutableSharedFlow<ChatEvent>()
            val user = ChatMessage(ChatRole.USER, "Hello")
            val construct =
                object : Construct by fake {
                    override val chatEvents = events
                    private var sends = 0

                    override suspend fun getConversation(conversation: String): Outcome<List<ChatMessage>> {
                        assertEquals("phone-chat", conversation)
                        return Outcome.Ok(listOf(user))
                    }

                    override suspend fun sendMessage(input: ChatInput): Outcome<Unit> {
                        events.emit(ChatEvent.Start("phone-chat"))
                        if (sends++ == 0) {
                            events.emit(ChatEvent.Delta("Unsaved answer"))
                            events.emit(ChatEvent.Error("cannot save"))
                        } else {
                            events.emit(ChatEvent.Delta("Saved answer"))
                            events.emit(ChatEvent.Done(stopped = false))
                        }
                        return Outcome.Ok(Unit)
                    }
                }
            val holder = holder(construct)
            holder.newChat()
            holder.send("Hello")
            runCurrent()
            val failed = holder.state.value.thread
            assertEquals(ChatReply.Failed("cannot save"), failed.reply)
            assertEquals(listOf(user), failed.messages)

            holder.retry()
            runCurrent()
            val answered = holder.state.value.thread
            assertEquals(listOf(user, ChatMessage(ChatRole.ASSISTANT, "Saved answer")), answered.messages)
        }

    @Test
    fun acceptedErrorBeforeStartClearsAnsweringAndKeepsThePromptForRetryAfterSettings() =
        runTest {
            val fake = FakeConstruct(backgroundScope)
            val events = MutableSharedFlow<ChatEvent>()
            val settings = FakeModelSettingsStore().apply { saveProvider("https://example.test", "Model", "sample") }
            val inputs = mutableListOf<ChatInput>()
            val construct =
                object : Construct by fake {
                    override val chatEvents = events

                    override suspend fun sendMessage(input: ChatInput): Outcome<Unit> {
                        inputs += input
                        if (inputs.size == 1) {
                            events.emit(ChatEvent.Error(NO_CHAT_MODEL))
                        } else {
                            events.emit(ChatEvent.Start("phone-chat"))
                            events.emit(ChatEvent.Delta("An answer"))
                            events.emit(ChatEvent.Done(stopped = false))
                        }
                        return Outcome.Ok(Unit)
                    }
                }
            val holder = holder(construct, settings)
            holder.newChat()
            holder.send("Hello")
            runCurrent()
            val state = holder.state.value
            assertFalse(state.answering)
            assertFalse(state.modelReady)
            val failed = state.thread
            assertTrue(failed.messages.isEmpty())
            assertEquals(ChatReply.Failed(NO_CHAT_MODEL), failed.reply)
            holder.retry()
            runCurrent()
            assertEquals(1, inputs.size)

            settings.saveProvider("https://example.test/v1", "Model", "sample")
            holder.refreshModel()
            runCurrent()
            holder.retry()
            runCurrent()
            assertEquals(List(2) { ChatInput("", "Hello") }, inputs)
            val answered = holder.state.value.thread
            assertEquals("phone-chat", answered.id)
            assertEquals(
                listOf(ChatMessage(ChatRole.USER, "Hello"), ChatMessage(ChatRole.ASSISTANT, "An answer")),
                answered.messages,
            )
        }

    @Test
    fun delayedMissingModelDoesNotDisableRetryAfterSettingsCommits() =
        runTest {
            val fake = FakeConstruct(backgroundScope)
            val events = MutableSharedFlow<ChatEvent>()
            val finishOldSend = CompletableDeferred<Unit>()
            val settings = FakeModelSettingsStore().apply { saveProvider("not a URL", "Old model", "sample") }
            val modelsUsed = mutableListOf<String>()
            val construct =
                object : Construct by fake {
                    override val chatEvents = events

                    override suspend fun sendMessage(input: ChatInput): Outcome<Unit> {
                        modelsUsed += settings.read().model
                        if (modelsUsed.size == 1) {
                            backgroundScope.launch {
                                finishOldSend.await()
                                events.emit(ChatEvent.Error(NO_CHAT_MODEL))
                            }
                        } else {
                            events.emit(ChatEvent.Start("phone-chat"))
                            events.emit(ChatEvent.Delta("An answer"))
                            events.emit(ChatEvent.Done(stopped = false))
                        }
                        return Outcome.Ok(Unit)
                    }
                }
            val holder = holder(construct, settings)
            holder.newChat()
            holder.send("Hello")
            runCurrent()
            assertTrue(holder.state.value.answering)

            settings.saveProvider("https://example.test/v1", "New model", "sample")
            holder.refreshModel()
            runCurrent()
            assertEquals("New model", holder.state.value.modelName)
            finishOldSend.complete(Unit)
            runCurrent()
            val failed = holder.state.value
            assertFalse(failed.answering)
            assertTrue(failed.modelReady)
            assertEquals(ChatReply.Failed(NO_CHAT_MODEL), failed.thread.reply)

            holder.retry()
            runCurrent()
            assertEquals(listOf("Old model", "New model"), modelsUsed)
            val answered = holder.state.value.thread
            assertEquals(
                listOf(ChatMessage(ChatRole.USER, "Hello"), ChatMessage(ChatRole.ASSISTANT, "An answer")),
                answered.messages,
            )
        }

    @Test
    fun rejectedSendLeavesNoUnstoredMessageAndCanBeRetried() =
        runTest {
            val fake = FakeConstruct(backgroundScope)
            val construct =
                object : Construct by fake {
                    private var first = true

                    override suspend fun sendMessage(input: ChatInput): Outcome<Unit> {
                        if (!first) return fake.sendMessage(input)
                        first = false
                        return Outcome.Failed("key refused")
                    }
                }
            val holder = holder(construct)
            holder.newChat()
            holder.send("Hello")
            runCurrent()
            assertEquals(
                ChatReply.Failed("key refused"),
                holder.state.value.thread.reply,
            )
            assertTrue(
                holder.state.value.thread.messages
                    .isEmpty(),
            )

            holder.retry()
            runCurrent()
            val thread = holder.state.value.thread
            assertEquals(listOf("Hello"), thread.messages.filter { it.role == ChatRole.USER }.map { it.text })
            assertEquals(FakeConstruct.CANNED_ANSWER.joinToString(""), thread.messages.last().text)
        }

    @Test
    fun aComputerThreadCanBeWrittenInAndDeleted() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope))
            val computer =
                holder.state.value.conversations
                    .first()
            assertEquals(ConversationOrigin.COMPUTER, computer.origin)
            holder.open(computer)
            runCurrent()
            val opened = holder.state.value.thread
            assertFalse(opened.continued)
            assertTrue(opened.messages.any { it.role == ChatRole.TOOL })

            holder.send("Carry on from the phone")
            runCurrent()
            val written = holder.state.value.thread
            assertEquals(computer.id, written.id)
            val carriedOn = ChatMessage(ChatRole.USER, "Carry on from the phone")
            assertEquals(opened.messages + carriedOn, written.messages.take(opened.messages.size + 1))
            assertEquals(FakeConstruct.CANNED_ANSWER.joinToString(""), written.messages.last().text)
            assertFalse(holder.state.value.answering)

            holder.delete(computer.id)
            runCurrent()
            assertTrue(holder.state.value.thread.isUntouched)
            assertFalse(holder.state.value.historyOpen)
            assertFalse(holder.hasChat(computer.id))
        }

    @Test
    fun aContinuedThreadSaysSoAndIsWrittenInAndDeletedLikeAnyOther() =
        runTest {
            val holder = holder(withContinuedSecondChat(FakeConstruct(backgroundScope)))
            val forked = holder.chatFrom(ConversationOrigin.CONTINUED)
            holder.open(forked)
            runCurrent()
            val opened = holder.state.value.thread
            assertTrue(opened.continued)
            assertTrue(opened.continuedNote.contains("continued on the phone"))

            holder.send("More on the phone")
            runCurrent()
            val written = holder.state.value.thread
            assertTrue(written.continued)
            assertTrue(written.messages.any { it == ChatMessage(ChatRole.USER, "More on the phone") })

            holder.delete(forked.id)
            runCurrent()
            assertTrue(holder.state.value.thread.isUntouched)
            assertFalse(holder.hasChat(forked.id))
        }

    @Test
    fun deletingAComputerChatLeavesTheChatsOfThePhone() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope))
            assertFalse(holder.state.value.hasPhoneChat)
            holder.newChat()
            holder.send("A chat of the phone")
            runCurrent()
            runCurrent()
            assertTrue(holder.state.value.hasPhoneChat)

            val computer = holder.chatFrom(ConversationOrigin.COMPUTER)
            holder.open(computer)
            runCurrent()
            holder.delete(computer.id)
            runCurrent()
            assertFalse(holder.hasChat(computer.id))
            assertTrue(holder.state.value.hasPhoneChat)
        }

    @Test
    fun theNoteAboutTheKeyShowsOnlyBeforeTheFirstChatOnThePhone() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope))
            assertEquals(KEY_NOTE, holder.state.value.keyNote)
            assertFalse(holder.state.value.hasPhoneChat)

            holder.open(
                holder.state.value.conversations
                    .first(),
            )
            runCurrent()
            assertTrue(holder.state.value.thread.keyNote)

            holder.newChat()
            assertTrue(holder.state.value.thread.keyNote)
            holder.send("The first chat")
            runCurrent()
            assertTrue(holder.state.value.hasPhoneChat)
            // The note stays for the chat it was shown in; it does not go while the person reads it.
            assertTrue(holder.state.value.thread.keyNote)

            holder.newChat()
            assertFalse(holder.state.value.thread.keyNote)
            holder.open(
                holder.state.value.conversations
                    .first { it.origin == ConversationOrigin.COMPUTER },
            )
            runCurrent()
            assertFalse(holder.state.value.thread.keyNote)
        }

    @Test
    fun theNoteAboutTheKeyDoesNotShowAgainOnceTheComputerForkedAChatTheKeyWroteIn() =
        runTest {
            val holder = holder(withContinuedSecondChat(FakeConstruct(backgroundScope)))
            // A fork is a chat the phone wrote in, so the key has been used; Delete all still leaves it out.
            assertFalse(holder.state.value.hasPhoneChat)
            assertTrue(holder.state.value.hasWrittenOnPhone)

            holder.newChat()
            assertFalse(holder.state.value.thread.keyNote)
            holder.open(holder.chatFrom(ConversationOrigin.COMPUTER))
            runCurrent()
            assertFalse(holder.state.value.thread.keyNote)
        }

    @Test
    fun theNoteAboutTheKeyShowsWhileTheListIsNotThereYet() =
        runTest {
            // Not run yet: the first read of the list has not come back, so the holder cannot know about any chat.
            val holder =
                ChatHolder(
                    FakeConstruct(backgroundScope),
                    FakeModelSettingsStore(),
                    backgroundScope,
                    StandardTestDispatcher(testScheduler),
                )

            holder.newChat()

            assertTrue(holder.state.value.listLoading)
            assertTrue(holder.state.value.thread.keyNote)
        }

    @Test
    fun refreshReadsModelChangesAfterReturningFromSettings() =
        runTest {
            val settings = FakeModelSettingsStore()
            val holder = holder(FakeConstruct(backgroundScope), settings)
            holder.newChat()
            holder.send("Wait for model setup")
            assertFalse(holder.state.value.modelReady)
            assertTrue(
                holder.state.value.thread.messages
                    .isEmpty(),
            )

            settings.saveProvider("https://example.test/v1", "Example model", "sample")
            holder.refresh()
            runCurrent()
            assertTrue(holder.state.value.modelReady)
            assertEquals("Example model", holder.state.value.modelName)
        }

    @Test
    fun theChatOpensOnANewChatWithTheListOneStepDown() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope))
            val state = holder.state.value

            assertTrue(state.thread.isUntouched)
            assertFalse(state.historyOpen)
            assertEquals(listOf("c1", "c2"), state.conversations.map { it.id })
        }

    @Test
    fun theHistoryOpensOverTheChatAndClosesBackToIt() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope))
            holder.changeDraft("Half a question")

            holder.openHistory()
            assertTrue(holder.state.value.historyOpen)
            holder.closeHistory()

            val state = holder.state.value
            assertFalse(state.historyOpen)
            assertTrue(state.thread.isUntouched)
            assertEquals("Half a question", state.draft)
        }

    @Test
    fun theHistoryReadsTheListAgainAsItOpens() =
        runTest {
            val fake = FakeConstruct(backgroundScope)
            var listed = fake.listConversations().valueOrNull().orEmpty()
            val construct =
                object : Construct by fake {
                    override suspend fun listConversations(): Outcome<List<ConversationSummary>> = Outcome.Ok(listed)
                }
            val holder = holder(construct)
            listed = listOf(ConversationSummary("c3", "From the computer", "2026-11-09T10:00:00Z")) + listed

            holder.openHistory()
            runCurrent()

            assertEquals(
                listOf("c3", "c1", "c2"),
                holder.state.value.conversations
                    .map { it.id },
            )
        }

    @Test
    fun openingAChatFromTheHistoryShowsItAndClosesTheHistory() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope))
            val computer = holder.chatFrom(ConversationOrigin.COMPUTER)
            holder.openHistory()

            holder.open(computer)
            runCurrent()

            val state = holder.state.value
            assertFalse(state.historyOpen)
            assertEquals(computer.id, state.thread.id)
            assertTrue(state.thread.messages.isNotEmpty())
        }

    @Test
    fun openingTheChatThatIsShownJustClosesTheHistory() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope))
            val computer = holder.chatFrom(ConversationOrigin.COMPUTER)
            holder.open(computer)
            runCurrent()
            val shown = holder.state.value.thread
            holder.openHistory()

            holder.open(computer)

            assertFalse(holder.state.value.historyOpen)
            assertEquals(shown, holder.state.value.thread)
        }

    @Test
    fun aNewChatFromTheHistoryClosesItAndStartsOver() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope))
            holder.open(holder.chatFrom(ConversationOrigin.COMPUTER))
            runCurrent()
            holder.openHistory()

            holder.newChat()

            assertFalse(holder.state.value.historyOpen)
            assertTrue(holder.state.value.thread.isUntouched)
        }

    @Test
    fun theHistoryOpensWhileAnAnswerRunsAndTheAnswerKeepsGoing() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope, deltaDelayMillis = 100))
            holder.newChat()
            holder.send("A question")
            runCurrent()
            assertTrue(holder.state.value.answering)

            holder.openHistory()
            holder.open(holder.chatFrom(ConversationOrigin.COMPUTER))
            holder.newChat()

            val state = holder.state.value
            assertTrue(state.historyOpen)
            assertTrue(state.answering)
            assertEquals(
                ChatRole.USER,
                state.thread.messages
                    .first()
                    .role,
            )
        }

    @Test
    fun askStartsANewChatWithTheThingInTheDraft() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope))
            holder.open(holder.chatFrom(ConversationOrigin.COMPUTER))
            runCurrent()
            holder.openHistory()

            holder.ask("Atlas")

            val state = holder.state.value
            assertFalse(state.historyOpen)
            assertTrue(state.thread.isUntouched)
            assertEquals("About “Atlas”: ", state.draft)
        }

    @Test
    fun askWhileAnsweringLeavesTheChatAsItIs() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope, deltaDelayMillis = 100))
            holder.newChat()
            holder.send("A question")
            runCurrent()
            holder.changeDraft("Half a follow-up")
            val before = holder.state.value

            holder.ask("Atlas")

            val state = holder.state.value
            assertTrue(state.answering)
            assertEquals(before.thread.id, state.thread.id)
            assertEquals("Half a follow-up", state.draft)
        }

    @Test
    fun deletingEverythingLeavesTheHistoryOpenOnAnEmptyList() =
        runTest {
            val holder = holder(FakeConstruct(backgroundScope))
            holder.newChat()
            holder.send("A chat of the phone")
            runCurrent()
            runCurrent()
            assertTrue(holder.state.value.hasPhoneChat)
            holder.openHistory()

            holder.delete(DELETE_ALL_CONVERSATIONS)
            runCurrent()

            val state = holder.state.value
            assertTrue(state.historyOpen)
            assertFalse(state.hasPhoneChat)
            assertTrue(state.thread.isUntouched)
        }

    @Test
    fun aNewChatNobodyWroteInFollowsTheListForTheNoteAboutTheKey() =
        runTest {
            val fake = FakeConstruct(backgroundScope)
            var listed = fake.listConversations().valueOrNull().orEmpty()
            val construct =
                object : Construct by fake {
                    override suspend fun listConversations(): Outcome<List<ConversationSummary>> = Outcome.Ok(listed)
                }
            val holder = holder(construct)
            assertTrue(holder.state.value.thread.keyNote)

            // A sync brings a chat the phone wrote in before: the key is known to work, so the note goes.
            listed = listed.map { if (it.id == "c2") it.copy(origin = ConversationOrigin.PHONE) else it }
            holder.refresh()
            runCurrent()

            assertFalse(holder.state.value.thread.keyNote)
        }

    private fun ChatHolder.chatFrom(origin: ConversationOrigin): ConversationSummary =
        state.value.conversations.first { it.origin == origin }

    private fun ChatHolder.hasChat(id: String): Boolean = state.value.conversations.any { it.id == id }

    /** [fake] with the sample chat `c2` the way a sync gives it after the phone wrote in a chat of the computer. */
    private fun withContinuedSecondChat(fake: FakeConstruct): Construct =
        object : Construct by fake {
            override suspend fun listConversations(): Outcome<List<ConversationSummary>> =
                Outcome.Ok(
                    fake.listConversations().valueOrNull().orEmpty().map {
                        if (it.id == "c2") it.copy(origin = ConversationOrigin.CONTINUED) else it
                    },
                )
        }

    private fun TestScope.holder(
        construct: Construct,
        settings: FakeModelSettingsStore =
            FakeModelSettingsStore().apply {
                saveProvider("https://example.test/v1", "Example model", "sample")
            },
    ): ChatHolder =
        ChatHolder(construct, settings, backgroundScope, StandardTestDispatcher(testScheduler)).also {
            runCurrent()
        }
}
