package cf.construct.mobile.core.construct

import cf.construct.mobile.core.model.ChatEvent
import cf.construct.mobile.core.model.ChatInput
import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.ConversationOrigin
import cf.construct.mobile.core.model.ConversationSummary
import cf.construct.mobile.core.model.DELETE_ALL_CONVERSATIONS
import cf.construct.mobile.core.model.DashboardDocument
import cf.construct.mobile.core.model.DashboardInput
import cf.construct.mobile.core.model.DashboardNumbers
import cf.construct.mobile.core.model.DayMinutes
import cf.construct.mobile.core.model.DocumentState
import cf.construct.mobile.core.model.EraseStarted
import cf.construct.mobile.core.model.GroupBy
import cf.construct.mobile.core.model.GroupMinutes
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.MemoryLearned
import cf.construct.mobile.core.model.MemoryLink
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.Period
import cf.construct.mobile.core.model.Position
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionAct
import cf.construct.mobile.core.model.TimeTrackerPeriod
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask
import cf.construct.mobile.core.model.WaitingAct
import cf.construct.mobile.core.model.Whose
import cf.construct.mobile.core.model.Widget
import cf.construct.mobile.core.model.WidgetKind
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.DelicateCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.datetime.TimeZone
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.time.Clock

/**
 * A [Construct] with seeded data and a canned streamed answer, for tests and previews. It keeps
 * its data in memory and talks to nothing.
 *
 * @param scope where the canned answer runs.
 * @param deltaDelayMillis the pause between the pieces of the answer.
 */
@OptIn(DelicateCoroutinesApi::class)
class FakeConstruct(
    private val scope: CoroutineScope,
    private val deltaDelayMillis: Long = 0,
) : Construct {
    private val threads = LinkedHashMap(seededConversations)
    private val stored = MutableStateFlow(MemoryFacts(seededFacts, FACTS_VERSION, seededLinks, seededLearned))
    private val suggested = MutableStateFlow<Outcome<List<Suggestion>>?>(Outcome.Ok(SuggestionSample.all))
    private val events = MutableSharedFlow<ChatEvent>(extraBufferCapacity = EVENT_BUFFER)
    private var answer: Job? = null
    private var erased = false
    private var trackerSent = true
    private var created = 0

    override val chatEvents: Flow<ChatEvent> = events.asSharedFlow()

    override val memoryFacts: Flow<Outcome<MemoryFacts>> = stored.map { Outcome.Ok(it) }

    override val suggestions: Flow<Outcome<List<Suggestion>>> = suggested.filterNotNull()

    private val waiting = MutableStateFlow<List<WaitingAct>>(emptyList())

    override val waitingActs: Flow<Outcome<List<WaitingAct>>> = waiting.map { Outcome.Ok(it) }

    override val wordsTaken: Flow<Boolean> = MutableStateFlow(true)

    override val itemsTaken: Flow<Boolean> = MutableStateFlow(true)

    override val stepsTold: Flow<Boolean> = MutableStateFlow(true)

    /** The fake has no computer to take a press: it waits. */
    override suspend fun actOnSuggestion(
        id: String,
        act: SuggestionAct,
    ): Outcome<Unit> {
        val known = (suggested.value as? Outcome.Ok)?.value?.any { it.id == id } == true
        if (!known) return Outcome.Failed("no such suggestion")
        waiting.value = waiting.value.filter { it.suggestionId != id } + WaitingAct(id, act)
        return Outcome.Ok(Unit)
    }

    /** The fake has no sync: what changes its conversations is the page's own call, which reads again. */
    override val conversationChanges: Flow<Unit> = MutableStateFlow(Unit)

    override val dashboardChanges: Flow<Unit> = MutableStateFlow(Unit)

    override suspend fun listConversations(): Outcome<List<ConversationSummary>> =
        Outcome.Ok(
            threads.entries
                .map { (summary, messages) ->
                    summary.copy(preview = messages.lastOrNull { it.role != ChatRole.TOOL }?.text.orEmpty())
                }.sortedByDescending { it.time },
        )

    override suspend fun getConversation(conversation: String): Outcome<List<ChatMessage>> {
        val thread = threads.entries.firstOrNull { it.key.id == conversation }?.value
        return if (thread == null) Outcome.Failed(NO_SUCH_CONVERSATION) else Outcome.Ok(thread)
    }

    override suspend fun deleteConversation(which: String): Outcome<Unit> {
        if (which == DELETE_ALL_CONVERSATIONS) {
            threads.clear()
        } else {
            threads.keys.removeAll { it.id == which }
        }
        return Outcome.Ok(Unit)
    }

    override suspend fun sendMessage(input: ChatInput): Outcome<Unit> {
        if (answer?.isActive == true) return Outcome.Failed(ANSWER_RUNNING)
        // The id and the time of a new chat are taken together, here, so two quick sends cannot mix them.
        val chat =
            threads.keys.firstOrNull { it.id == input.conversation }
                ?: ConversationSummary(
                    id = input.conversation.ifEmpty { "new-${created + 1}" },
                    title = input.message.take(TITLE_LENGTH),
                    time = newChatTime(++created),
                    origin = ConversationOrigin.PHONE,
                )
        // ATOMIC: a stop that comes before the body runs still reaches the `finally` below.
        answer = scope.launch(start = CoroutineStart.ATOMIC) { streamAnswer(chat, input) }
        return Outcome.Ok(Unit)
    }

    override suspend fun stopAnswer() {
        answer?.cancel()
    }

    private suspend fun streamAnswer(
        chat: ConversationSummary,
        input: ChatInput,
    ) {
        var stopped = true
        try {
            events.emit(ChatEvent.Start(chat.id))
            events.emit(ChatEvent.Tool(CANNED_TOOL_LINE))
            for (piece in CANNED_ANSWER) {
                // Without a delay nothing else suspends, so a stop is looked for here.
                currentCoroutineContext().ensureActive()
                delay(deltaDelayMillis)
                events.emit(ChatEvent.Delta(piece))
            }
            stopped = false
        } finally {
            // However the answer ends, the end goes out.
            withContext(NonCancellable) {
                record(chat, input, stopped)
                events.emit(ChatEvent.Done(stopped))
            }
        }
    }

    /** After the seeded chats; each new chat is a second later than the one before, up to a day. */
    private fun newChatTime(count: Int): String {
        val hours = (count / SECONDS_PER_HOUR).toString().padStart(2, '0')
        val minutes = (count % SECONDS_PER_HOUR / SECONDS_PER_MINUTE).toString().padStart(2, '0')
        val seconds = (count % SECONDS_PER_MINUTE).toString().padStart(2, '0')
        return "$NEW_CHAT_DAY$hours:$minutes:${seconds}Z"
    }

    private fun record(
        summary: ConversationSummary,
        input: ChatInput,
        stopped: Boolean,
    ) {
        val earlier = threads[summary].orEmpty()
        val reply =
            if (stopped) {
                emptyList()
            } else {
                listOf(
                    ChatMessage(ChatRole.ASSISTANT, CANNED_ANSWER.joinToString("")),
                )
            }
        threads[summary] = earlier + ChatMessage(ChatRole.USER, input.message) + reply
    }

    /**
     * Replaces the profile with a large example one, as full as the design's: for the screenshot tours of the debug
     * builds. The things were learned the hours and days before this call. It stands for a computer that has sent its
     * profile and no Time tracker yet, so the Memory page lists every work thing and marks none of them.
     */
    fun useExampleProfile() {
        stored.value = exampleProfile()
        trackerSent = false
    }

    /**
     * Sets what the copy gives for the suggestions, for the screenshot tours of the debug builds: a list, a failed
     * read, or `null` for a copy that is not read yet (the flow gives nothing).
     */
    fun useSuggestions(read: Outcome<List<Suggestion>>?) {
        suggested.value = read
    }

    override suspend fun getMemoryVersion(): Outcome<Long?> = Outcome.Ok(stored.value.version)

    override suspend fun deleteMemoryFact(factId: String): Outcome<Unit> {
        // A forgotten thing takes what it owns, and the links and sources of both, with it.
        stored.update {
            val gone =
                it.facts
                    .filter { fact ->
                        fact.factId == factId || fact.owner == factId
                    }.map { it.factId }
                    .toSet()
            it.copy(
                facts = it.facts.filterNot { fact -> fact.factId in gone },
                links = it.links.filterNot { link -> link.from in gone || link.to in gone },
                learned = it.learned.filterNot { source -> source.factId in gone },
            )
        }
        return Outcome.Ok(Unit)
    }

    override suspend fun eraseEverything(): Outcome<EraseStarted> {
        val already = erased
        stored.value = MemoryFacts(emptyList(), null)
        suggested.value = Outcome.Ok(emptyList())
        threads.clear()
        erased = true
        return Outcome.Ok(EraseStarted(running = already))
    }

    override suspend fun getErasing(): Outcome<Boolean> = Outcome.Ok(false)

    override suspend fun getDashboardNumbers(input: DashboardInput): Outcome<DashboardNumbers> {
        val days = input.days.mapIndexed { index, day -> DayMinutes(day.label, MINUTES_PER_DAY * (index % 3 + 1)) }
        val total = days.sumOf { it.minutes }
        val groups =
            GROUP_KEYS.mapIndexed { index, key ->
                val minutes = total * GROUP_PERCENT[index] / PERCENT
                GroupMinutes(key, minutes, GROUP_PERCENT[index] / PERCENT.toDouble(), sessions = index + 1)
            }
        return Outcome.Ok(DashboardNumbers(total, sessionCount = days.size * 2, days = days, groups = groups))
    }

    /**
     * Two tasks for any day or week, until everything is erased or the example profile is used; then nothing was
     * sent.
     */
    override suspend fun getTimeTracker(
        span: TrackerSpan,
        start: String,
    ): Outcome<TimeTrackerPeriod> {
        if (erased || !trackerSent) return Outcome.Failed("the computer has not sent this period")
        val tasks =
            listOf(
                TrackerTask("Plan the release", "Atlas", "Planning", "ATL-1", "atlas", MINUTES_PER_DAY, 1),
                TrackerTask("Size the market", "Atlas", "Market analysis", "No ticket", "atlas", MINUTES_PER_DAY, 2),
            )
        val days = listOf(DayMinutes(start, tasks.sumOf { it.minutes }))
        return Outcome.Ok(TimeTrackerPeriod(span, start, days.sumOf { it.minutes }, 3, days, tasks))
    }

    override suspend fun getDashboardDocument(): Outcome<DocumentState> =
        Outcome.Ok(DocumentState(seededDocument, null))

    companion object {
        const val ANSWER_RUNNING = "an answer is running"

        /**
         * The example profile with the data of the mobile design prototype, as it stands now: for the screenshot tours
         * and the design reviews of the debug builds, which can also write it into the phone's copy.
         */
        fun exampleProfile(): MemoryFacts = MemorySample.profile(Clock.System.now(), TimeZone.currentSystemDefault())

        /** The profile's version the fake reports until everything is erased. */
        const val FACTS_VERSION = 3L
        const val CANNED_TOOL_LINE = "Looked up your profile"
        val CANNED_ANSWER = listOf("Here is ", "a canned ", "answer.")

        private const val EVENT_BUFFER = 64
        private const val TITLE_LENGTH = 60

        private const val NEW_CHAT_DAY = "2026-01-03T"
        private const val SECONDS_PER_MINUTE = 60
        private const val SECONDS_PER_HOUR = 3600
        private const val MINUTES_PER_DAY = 60
        private const val PERCENT = 100
        private val GROUP_KEYS = listOf("alpha", "beta")
        private val GROUP_PERCENT = listOf(70, 30)

        val seededConversations: Map<ConversationSummary, List<ChatMessage>> =
            mapOf(
                ConversationSummary("c1", "What do you know about me?", "2026-01-02T09:00:00Z") to
                    listOf(
                        ChatMessage(ChatRole.USER, "What do you know about me?"),
                        ChatMessage(ChatRole.TOOL, "Looked up your profile"),
                        ChatMessage(ChatRole.ASSISTANT, "You are a mobile developer who prefers short answers."),
                    ),
                ConversationSummary("c2", "Plan my week", "2026-01-01T18:30:00Z") to
                    listOf(
                        ChatMessage(ChatRole.USER, "Plan my week"),
                        ChatMessage(ChatRole.ASSISTANT, "Start with the release notes on Monday."),
                    ),
            )

        /** The things of the example profile: Priya Shah and the project she works on. */
        val seededFacts: List<MemoryFact> =
            listOf(
                MemoryFact(
                    "t1",
                    "identity",
                    "identity",
                    buildJsonObject {
                        put("name", "Priya Shah")
                        put("title", "Product designer")
                    },
                    "2026-01-01T08:00:00Z",
                    space = "work",
                ),
                MemoryFact(
                    "t2",
                    "project",
                    "project",
                    buildJsonObject {
                        put("name", "Construct onboarding")
                        put("status", "active")
                    },
                    "2026-01-01T08:01:00Z",
                    space = "work",
                ),
                MemoryFact(
                    "t3",
                    "commitment",
                    "commitment",
                    buildJsonObject {
                        put("title", "Review the first-run flow")
                        put("due", "2026-01-09")
                    },
                    "2026-01-01T08:02:00Z",
                    space = "work",
                    owner = "t2",
                ),
            )

        val seededLinks: List<MemoryLink> = listOf(MemoryLink("t1", "works_on", "t2", JsonObject(emptyMap())))

        val seededLearned: List<MemoryLearned> = listOf(MemoryLearned("t2", "editor", 3))

        val seededDocument =
            DashboardDocument(
                title = "My week",
                period = Period.THIS_WEEK,
                sessions = Whose.ALL,
                widgets =
                    listOf(
                        Widget("total", WidgetKind.TOTAL, Position(0, 0, 4, 2)),
                        Widget("days", WidgetKind.BARS_PER_DAY, Position(4, 0, 8, 2)),
                        Widget("by-project", WidgetKind.TABLE, Position(0, 2, 12, 4), groupBy = GroupBy.PROJECT),
                    ),
            )
    }
}
