package cf.construct.mobile.core.database

import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.model.ChatInput
import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.ConversationSummary
import cf.construct.mobile.core.model.DashboardDocument
import cf.construct.mobile.core.model.DashboardInput
import cf.construct.mobile.core.model.DayMinutes
import cf.construct.mobile.core.model.DocumentProblem
import cf.construct.mobile.core.model.DocumentState
import cf.construct.mobile.core.model.EntityKind
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.Period
import cf.construct.mobile.core.model.TimeTrackerPeriod
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask
import cf.construct.mobile.core.model.Whose
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** What only the store does, beside what [ConstructContract] asks of every implementation. */
@OptIn(ExperimentalCoroutinesApi::class)
class DatabaseConstructTest {
    private val driver = newInMemoryDriver()
    private val store = CopyStore(driver)

    @Test
    fun conversationsSortByInstantAndTruncateTitlesByCodePoint() {
        val older = "2026-01-02T03:04:05Z"
        val newer = "2026-01-02T03:04:05.001Z"
        val title = "🌱".repeat(60)
        store.saveConversation(ConversationSummary("computer", "Older", older), emptyList())
        store.appendPhoneRecord(
            PhoneRecord("phone", newer, ChatMessage(ChatRole.USER, title + " and more")),
            0,
            "turn",
        )
        val chats = store.conversations()
        assertEquals(listOf("phone", "computer"), chats.map { it.id })
        assertEquals(title, chats.first().title)
    }

    private val construct = DatabaseConstruct(store, Dispatchers.Unconfined)

    @Test
    fun removingTheComputerCopyKeepsPhoneMessagesAndRecords() {
        store.seedWithSampleData()
        val message = ChatMessage(ChatRole.USER, "A phone message")
        store.appendPhoneRecord(PhoneRecord("phone", "2026-01-02T03:04:05Z", message), 0, "phone record")
        val copiedChat = store.conversations().first { it.id != "phone" }

        repeat(2) { store.removeComputerCopy() }

        assertEquals(listOf("phone"), store.conversations().map { it.id })
        assertEquals(listOf(message), store.messages("phone"))
        assertEquals(listOf("phone record"), store.chatRecords("phone"))
        assertNull(store.messages(copiedChat.id))
        assertEquals(MemoryFacts(emptyList(), null), store.facts())
        assertEquals(DocumentState(null, null), store.document())
    }

    @Test
    fun theCopyRefusesToDeleteAFactAndHoldsItAsItWas() =
        runTest {
            store.seedWithSampleData()
            val facts = construct.memoryFacts.first()
            assertEquals(Outcome.Failed(DatabaseConstruct.FACTS_READ_ONLY), construct.deleteMemoryFact("f1"))
            assertEquals(facts, construct.memoryFacts.first())
        }

    @Test
    fun sendingFailsBecauseNothingAnswersYet() =
        runTest {
            assertEquals(Outcome.Failed("not available yet"), construct.sendMessage(ChatInput("c1", "Hi")))
        }

    @Test
    fun stoppingChangesNothingAndNoEventComes() =
        runTest {
            val chat = ConversationSummary("c1", "Hi", "2026-01-01T00:00:00Z")
            store.saveConversation(chat, listOf(ChatMessage(ChatRole.USER, "Hi")))
            construct.sendMessage(ChatInput("c1", "Again"))
            construct.stopAnswer()
            assertEquals(emptyList(), construct.chatEvents.toList())
            assertEquals(Outcome.Ok(listOf(chat.copy(preview = "Hi"))), construct.listConversations())
            assertEquals(Outcome.Ok(listOf(ChatMessage(ChatRole.USER, "Hi"))), construct.getConversation("c1"))
        }

    @Test
    fun anEmptyCopyAnswersWithEmptyReads() =
        runTest {
            assertEquals(Outcome.Ok(emptyList<ConversationSummary>()), construct.listConversations())
            assertEquals(Outcome.Ok(MemoryFacts(emptyList(), null)), construct.memoryFacts.first())
            assertEquals(Outcome.Ok(DocumentState(null, null)), construct.getDashboardDocument())
        }

    @Test
    fun theTimeTrackerOfADayAndOfAWeekIsReadThroughTheConstructAndAnUnsentOneFails() =
        runTest {
            val task = TrackerTask("Plan", "Atlas", "Planning", "No ticket", "atlas", 90, 1)
            val days = listOf(DayMinutes("2026-12-01", 90))
            val day = TimeTrackerPeriod(TrackerSpan.DAY, "2026-12-01", 90, 1, days, listOf(task))
            val week = day.copy(span = TrackerSpan.WEEK, start = "2026-11-30")
            store.saveTracker(day)
            store.saveTracker(week)

            assertEquals(Outcome.Ok(day), construct.getTimeTracker(TrackerSpan.DAY, "2026-12-01"))
            assertEquals(Outcome.Ok(week), construct.getTimeTracker(TrackerSpan.WEEK, "2026-11-30"))
            val unsent = Outcome.Failed("the computer has not sent this period")
            assertEquals(unsent, construct.getTimeTracker(TrackerSpan.DAY, "2026-12-02"))
            assertEquals(unsent, construct.getTimeTracker(TrackerSpan.WEEK, "2026-12-01"))

            construct.eraseEverything()

            assertEquals(unsent, construct.getTimeTracker(TrackerSpan.DAY, "2026-12-01"))
        }

    @Test
    fun numbersThatWereNeverStoredFail() =
        runTest {
            assertEquals(Outcome.Failed("no numbers for these days"), construct.getDashboardNumbers(contractInput))
        }

    @Test
    fun numbersAreKeptForExactlyTheInputTheyWereCountedFor() =
        runTest {
            store.saveNumbers(contractInput, contractNumbers)
            val otherSessions = (contractInput as DashboardInput.ForSessions).copy(sessions = Whose.ALL)
            val otherDays = DashboardInput.ForSessions(contractInput.days.take(1), Whose.OWN)
            assertEquals(Outcome.Ok(contractNumbers), construct.getDashboardNumbers(contractInput))
            assertEquals(Outcome.Failed("no numbers for these days"), construct.getDashboardNumbers(otherSessions))
            assertEquals(Outcome.Failed("no numbers for these days"), construct.getDashboardNumbers(otherDays))
        }

    @Test
    fun aRowThatCannotBeReadFailsTheReadAndNotTheCaller() =
        runTest {
            store.saveFacts(MemoryFacts(emptyList(), 2L))
            driver.execute(
                null,
                "INSERT INTO fact VALUES ('f9', 'ROLE', 'title', 'not json', '2026-01-01T08:00:00Z', NULL)",
                0,
            )
            driver.execute(
                null,
                "INSERT INTO fact VALUES ('f8', 'GONE', 'title', '\"x\"', '2026-01-01T08:00:00Z', NULL)",
                0,
            )
            assertEquals(Outcome.Failed(DatabaseConstruct.UNREADABLE), construct.memoryFacts.first())
            assertEquals(Outcome.Ok(2L), construct.getMemoryVersion())
            driver.execute(null, "DELETE FROM fact WHERE fact_id = 'f9'", 0)
            assertEquals(Outcome.Failed(DatabaseConstruct.UNREADABLE), construct.memoryFacts.first())
            driver.execute(null, "DELETE FROM fact WHERE fact_id = 'f8'", 0)
            assertEquals(Outcome.Ok(MemoryFacts(emptyList(), 2L)), construct.memoryFacts.first())
        }

    @Test
    fun aFailedReadIsAnItemAndTheStreamGoesOnToTheFactsOnceTheyCanBeRead() =
        runTest {
            store.saveFacts(MemoryFacts(emptyList(), 2L))
            driver.execute(
                null,
                "INSERT INTO fact VALUES ('f9', 'ROLE', 'title', 'not json', '2026-01-01T08:00:00Z', NULL)",
                0,
            )
            val seen = collectFacts(construct)
            runCurrent()
            assertEquals(listOf(Outcome.Failed(DatabaseConstruct.UNREADABLE)), seen)

            driver.execute(null, "DELETE FROM fact WHERE fact_id = 'f9'", 0)
            driver.notifyListeners("fact")
            runCurrent()

            assertEquals(Outcome.Ok(MemoryFacts(emptyList(), 2L)), seen.last())
            assertEquals(2, seen.size)
        }

    @Test
    fun aWriteToTheCopyGivesANewValueToACollectorThatIsAlreadyCollecting() =
        runTest {
            val (first, second) = FakeConstruct.seededFacts
            val seen = collectFacts(construct)
            runCurrent()
            assertEquals(listOf(Outcome.Ok(MemoryFacts(emptyList(), null))), seen)

            store.saveFacts(MemoryFacts(listOf(first), 1L))
            runCurrent()
            store.saveFacts(MemoryFacts(listOf(first, second), 2L))
            runCurrent()

            assertEquals(
                listOf(
                    Outcome.Ok(MemoryFacts(emptyList(), null)),
                    Outcome.Ok(MemoryFacts(listOf(first), 1L)),
                    Outcome.Ok(MemoryFacts(listOf(first, second), 2L)),
                ),
                seen,
            )
        }

    @Test
    fun theFactsOfAWriteReachTheCollectorWholeAndNeverHalfWritten() =
        runTest {
            val (first, second, third) = FakeConstruct.seededFacts
            store.saveFacts(MemoryFacts(listOf(first, second), 1L))
            val seen = collectFacts(construct)
            runCurrent()

            // The write empties the table before it fills it again; the collector sees only the end.
            store.saveFacts(MemoryFacts(listOf(third), 2L))
            runCurrent()

            assertEquals(
                listOf(
                    Outcome.Ok(MemoryFacts(listOf(first, second), 1L)),
                    Outcome.Ok(MemoryFacts(listOf(third), 2L)),
                ),
                seen,
            )
        }

    @Test
    fun aWriteThatLeavesTheFactsAsTheyWereGivesNothing() =
        runTest {
            val fact = FakeConstruct.seededFacts.first()
            store.saveFacts(MemoryFacts(listOf(fact), 1L))
            val seen = collectFacts(construct)
            runCurrent()

            store.saveFacts(MemoryFacts(listOf(fact), 1L))
            store.markSynced("2026-01-02T10:00:00Z")
            runCurrent()

            assertEquals(listOf(Outcome.Ok(MemoryFacts(listOf(fact), 1L))), seen)
        }

    @Test
    fun aNewVersionWithTheSameFactsGivesANewValue() =
        runTest {
            val fact = FakeConstruct.seededFacts.first()
            store.saveFacts(MemoryFacts(emptyList(), 1L))
            val seen = collectFacts(construct)
            runCurrent()

            // Each write changes one thing. The first leaves the table empty, so no row changes at all.
            store.saveFacts(MemoryFacts(emptyList(), 2L))
            runCurrent()
            store.saveFacts(MemoryFacts(listOf(fact), 2L))
            runCurrent()
            store.saveFacts(MemoryFacts(listOf(fact), 3L))
            runCurrent()

            assertEquals(
                listOf(
                    Outcome.Ok(MemoryFacts(emptyList(), 1L)),
                    Outcome.Ok(MemoryFacts(emptyList(), 2L)),
                    Outcome.Ok(MemoryFacts(listOf(fact), 2L)),
                    Outcome.Ok(MemoryFacts(listOf(fact), 3L)),
                ),
                seen,
            )
        }

    @Test
    fun aKeyTheTypeNoLongerHasIsIgnoredWhenAStoredRowIsRead() =
        runTest {
            val row = "'{\"title\":\"Week\",\"period\":\"TODAY\",\"sessions\":\"ALL\",\"widgets\":[],\"removed\":1}'"
            driver.execute(null, "INSERT INTO document VALUES (1, $row, NULL)", 0)
            val document = DashboardDocument("Week", Period.TODAY, Whose.ALL, emptyList())
            assertEquals(Outcome.Ok(DocumentState(document, null)), construct.getDashboardDocument())
        }

    @Test
    fun savingFactsReplacesTheFactsThatWereThere() {
        val (first, second, third) = FakeConstruct.seededFacts
        store.saveFacts(MemoryFacts(listOf(first, second), 1L))
        store.saveFacts(MemoryFacts(listOf(third), 2L))
        assertEquals(MemoryFacts(listOf(third), 2L), store.facts())
    }

    @Test
    fun erasingEmptiesTheDashboardAndTheNumbersToo() =
        runTest {
            store.saveDocument(DocumentState(FakeConstruct.seededDocument, null))
            store.saveNumbers(contractInput, contractNumbers)
            store.markSynced("2026-01-02T10:00:00Z")
            construct.eraseEverything()
            assertEquals(Outcome.Ok(DocumentState(null, null)), construct.getDashboardDocument())
            assertEquals(Outcome.Failed("no numbers for these days"), construct.getDashboardNumbers(contractInput))
            assertNull(store.lastSync())
        }

    @Test
    fun savingAConversationAgainReplacesItsMessages() {
        val chat = ConversationSummary("c1", "Hi", "2026-01-01T00:00:00Z")
        store.saveConversation(chat, listOf(ChatMessage(ChatRole.USER, "Hi"), ChatMessage(ChatRole.TOOL, "Looked")))
        store.saveConversation(chat, listOf(ChatMessage(ChatRole.USER, "Hi")))
        assertEquals(listOf(ChatMessage(ChatRole.USER, "Hi")), store.messages("c1"))
    }

    @Test
    fun hiddenRecordsAndOriginSurviveConversationUpdatesAndAreDeletedWithIt() {
        val chat = ConversationSummary("c1", "Hi", "2026-01-01T00:00:00Z")
        store.appendPhoneRecord(PhoneRecord(chat.id, chat.time, ChatMessage(ChatRole.USER, "Hi")), 0, "turn")
        store.appendPhoneRecord(PhoneRecord(chat.id, chat.time, null), 2, "result")
        store.appendPhoneRecord(PhoneRecord(chat.id, chat.time, null), 1, "call")
        store.saveConversation(chat.copy(title = "Updated"), listOf(ChatMessage(ChatRole.USER, "Hi")))
        assertEquals("phone", store.conversationOrigin("c1"))
        assertEquals(listOf("turn", "call", "result"), store.chatRecords("c1"))
        assertEquals(listOf(ChatMessage(ChatRole.USER, "Hi")), store.messages("c1"))
        store.deleteConversation("c1")
        assertNull(store.conversationOrigin("c1"))
        assertEquals(emptyList(), store.chatRecords("c1"))
    }

    @Test
    fun aConversationWithoutMessagesIsStillThere() {
        store.saveConversation(ConversationSummary("c1", "Empty", "2026-01-01T00:00:00Z"), emptyList())
        assertEquals(emptyList(), store.messages("c1"))
        assertNull(store.messages("c2"))
    }

    @Test
    fun aFactWithFieldsOfItsOwnKeepsThem() {
        val value = buildJsonObject { put("city", "Paris") }
        val fact = MemoryFact("f1", EntityKind.IDENTITY, "home", value, "2026-01-01T08:00:00Z", "editor")
        store.saveFacts(MemoryFacts(listOf(fact), 7L))
        assertEquals(MemoryFacts(listOf(fact), 7L), store.facts())
    }

    @Test
    fun theProblemOfTheDocumentIsKeptWithTheLastGoodOne() {
        val document = DashboardDocument("Week", Period.TODAY, Whose.ALL, emptyList())
        val problem = DocumentProblem(DocumentProblem.Kind.LINE, "3:7", "unexpected character")
        store.saveDocument(DocumentState(document, problem))
        assertEquals(DocumentState(document, problem), store.document())
    }

    @Test
    fun theLastSyncIsKeptAndEmptiedWithEverythingElse() {
        assertNull(store.lastSync())
        store.markSynced("2026-01-02T10:00:00Z")
        store.markSynced("2026-01-03T10:00:00Z")
        assertEquals("2026-01-03T10:00:00Z", store.lastSync())
        store.deleteEverything()
        assertNull(store.lastSync())
    }

    @Test
    fun savingFactsKeepsTheTimeOfTheLastSync() {
        store.markSynced("2026-01-02T10:00:00Z")
        store.saveFacts(MemoryFacts(emptyList(), 1L))
        assertEquals("2026-01-02T10:00:00Z", store.lastSync())
    }
}
