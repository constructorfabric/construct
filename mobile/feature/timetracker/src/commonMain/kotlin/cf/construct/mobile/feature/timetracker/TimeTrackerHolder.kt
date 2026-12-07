package cf.construct.mobile.feature.timetracker

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.database.DatabaseConstruct
import cf.construct.mobile.core.database.SyncRecord
import cf.construct.mobile.core.model.ActivityTotal
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.SessionGroup
import cf.construct.mobile.core.model.SessionSpan
import cf.construct.mobile.core.model.TimeTrackerPeriod
import cf.construct.mobile.core.model.TrackerActivity
import cf.construct.mobile.core.model.TrackerSessions
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.datetime.DateTimeUnit
import kotlinx.datetime.LocalDate
import kotlinx.datetime.TimeZone
import kotlinx.datetime.isoDayNumber
import kotlinx.datetime.number
import kotlinx.datetime.plus
import kotlinx.datetime.toLocalDateTime
import kotlin.time.Clock
import kotlin.time.Instant

/**
 * Turns the computer's Time tracker as the phone's copy holds it into one [TimeTrackerState]: the day or the week the
 * person is on, the time spent by project, activity type or ticket, and the tasks. It reads only [construct], which is
 * the phone's copy, and never asks the computer, so it works with the computer off. It changes nothing. It is plain
 * common Kotlin with no Android type.
 *
 * The phone counts nothing of its own: the computer sends each day and each week (Monday to Sunday) it has counted,
 * and the holder only adds the tasks up by project, activity type or ticket, as the computer's page does. A day or a
 * week the copy has no entry for is [TimeTrackerState.notSent], not a period with no time.
 *
 * The copy is watched, so a sync shows by itself. Call [refresh] and run [scope] on one thread, the main one, as the
 * other holders.
 *
 * @param record what the copy remembers: the computer's time zone and when the copy was last brought up to date.
 * @param now the time, for "today".
 * @param storage where [record] is read.
 */
@Suppress("TooManyFunctions")
class TimeTrackerHolder(
    private val construct: Construct,
    private val record: () -> SyncRecord,
    private val scope: CoroutineScope,
    private val now: () -> Instant,
    private val storage: CoroutineDispatcher,
) {
    /** For Swift, which sees no default arguments: the clock of the phone, and the default dispatcher for storage. */
    constructor(
        construct: Construct,
        record: () -> SyncRecord,
        scope: CoroutineScope,
    ) : this(construct, record, scope, { Clock.System.now() }, Dispatchers.Default)

    /** What the person chose: day or week, which day (none: today, whenever today is) and how the time is added up. */
    private data class Choice(
        val span: TrackerSpan = TrackerSpan.DAY,
        val day: LocalDate? = null,
        val by: SpentBy = SpentBy.PROJECT,
    )

    private val choice = MutableStateFlow(Choice())
    private val mutableState = MutableStateFlow(TimeTrackerState())
    val state: StateFlow<TimeTrackerState> = mutableState.asStateFlow()
    private var watching: Job? = null

    /** The period on screen, whose sessions a row opens, and the computer's zone they are shown in. */
    private var shown: TimeTrackerPeriod? = null
    private var zone: TimeZone = TimeZone.currentSystemDefault()

    init {
        refresh()
    }

    /** Starts the watch again, to read at once. What is on screen stays while it runs. */
    fun refresh() {
        watching?.cancel()
        mutableState.update { it.copy(loading = true, failure = null) }
        watching =
            scope.launch {
                combine(choice, construct.dashboardChanges) { chosen, _ -> chosen }.collectLatest { show(it) }
            }
    }

    fun showSpan(span: TrackerSpan) = choice.update { it.copy(span = span) }

    fun showBy(by: SpentBy) = choice.update { it.copy(by = by) }

    /** Opens the sessions of the row [name] of the time spent, as it is added up now. */
    fun openRow(name: String) {
        val kind =
            when (mutableState.value.by) {
                SpentBy.PROJECT -> "project"
                SpentBy.ACTIVITY -> "activity"
                SpentBy.TICKET -> "ticket"
            }
        open(name, kind, name, if (kind == "ticket") linkOf(name) else "")
    }

    /**
     * Opens the sessions of [task]. The row of the tasks the computer folded opens those of the tasks of its
     * project and ticket that are not listed.
     */
    fun openTask(task: TrackerTask) {
        if (task.name != OTHER_TASKS) {
            open(task.name, "task", keyOf(task), task.ticketUrl)
            return
        }
        val listed =
            mutableState.value.tasks
                .map(::keyOf)
                .toSet()
        val folded =
            shown
                ?.sessions
                ?.groups
                ?.get("task")
                .orEmpty()
                .filter { group ->
                    val parts = group.name.split(SEP)
                    group.name !in listed &&
                        parts.getOrNull(PROJECT_PART) == task.project &&
                        parts.getOrNull(TICKET_PART).orEmpty().ifEmpty { NO_TICKET } ==
                        task.ticket.ifEmpty { NO_TICKET }
                }
        val spans =
            folded
                .flatMap { it.spans }
                .groupBy { it.session }
                .map { (session, list) ->
                    SessionSpan(session, list.minOf { it.first }, list.maxOf { it.last }, list.sumOf { it.minutes })
                }
        show(task.name, shown?.sessions, SessionGroup(task.name, spans).takeIf { folded.isNotEmpty() }, task.ticketUrl)
    }

    private fun keyOf(task: TrackerTask) =
        listOf(task.name, task.product, task.activity, task.ticket, task.project).joinToString(SEP)

    /** Closes the sessions that are open. */
    fun closeSessions() = mutableState.update { it.copy(sessions = null) }

    /** The link of [ticket] in its tracker, as a task of it carries it; empty when none does. */
    private fun linkOf(ticket: String): String =
        shown
            ?.tasks
            ?.firstOrNull { it.ticket == ticket && it.ticketUrl.isNotEmpty() }
            ?.ticketUrl
            .orEmpty()

    private fun open(
        title: String,
        kind: String,
        key: String,
        link: String,
    ) {
        val behind = shown?.sessions
        show(title, behind, behind?.groups?.get(kind)?.firstOrNull { it.name == key }, link)
    }

    private fun show(
        title: String,
        behind: TrackerSessions?,
        group: SessionGroup?,
        link: String,
    ) {
        val lines =
            if (behind == null || group == null) {
                emptyList()
            } else {
                group.spans.sortedBy { it.first }.map { span ->
                    val session = behind.sessions[span.session]
                    SessionLine(
                        start = clockOf(behind.base + span.first),
                        end = clockOf(behind.base + span.last + 1),
                        minutes = span.minutes,
                        tool = session.tool,
                        project = session.project,
                        ticket = session.ticket,
                        session = session.id,
                        ticketUrl = linkOf(session.ticket),
                    )
                }
            }
        mutableState.update { it.copy(sessions = OpenSessions(title, lines, sent = group != null, ticketUrl = link)) }
    }

    /** A minute since the epoch as the computer's clock shows it: the time, and the day before it in a week. */
    private fun clockOf(minute: Long): String {
        val at = Instant.fromEpochSeconds(minute * SECONDS_PER_MINUTE).toLocalDateTime(zone)
        val time = "${at.hour.toString().padStart(2, '0')}:${at.minute.toString().padStart(2, '0')}"
        return if (mutableState.value.span ==
            TrackerSpan.WEEK
        ) {
            "${at.day} ${MONTHS[at.month.number - 1]} $time"
        } else {
            time
        }
    }

    /** One day back, or one week back when the page counts weeks. No limit: the copy may hold nothing there. */
    fun previous() = move(-1)

    /** One day on, or one week on; nothing past today's. */
    fun next() = move(1)

    /** Back to today, and staying on today when the day changes. */
    fun showToday() = choice.update { it.copy(day = null) }

    /** Stands on a date of the computer's calendar. A date that does not exist is ignored; one after today is today. */
    fun pick(day: TrackerDay) {
        val date = day.toDateOrNull() ?: return
        val today = mutableState.value.today?.toDateOrNull()
        choice.update { it.copy(day = if (today != null && date > today) today else date) }
    }

    private fun move(direction: Int) {
        val today = mutableState.value.today?.toDateOrNull() ?: return
        choice.update { chosen ->
            val from = minOf(chosen.day ?: today, today)
            val to = from.plus(direction * length(chosen.span), DateTimeUnit.DAY)
            if (first(chosen.span, to) > today) chosen else chosen.copy(day = minOf(to, today))
        }
    }

    private suspend fun show(chosen: Choice) {
        val remembered = remembered(record, storage)
        if (remembered == null) {
            mutableState.update { it.copy(loading = false, failure = UNREADABLE) }
            return
        }
        zone = zoneOf(remembered.zone)
        val today = now().toLocalDateTime(zone).date
        val day = chosen.day?.let { minOf(it, today) } ?: today
        val first = first(chosen.span, day)
        val last = last(chosen.span, day)
        val base =
            TimeTrackerState(
                loading = false,
                hasCopy = remembered.dashboardToken != null,
                span = chosen.span,
                by = chosen.by,
                day = day.toTrackerDay(),
                first = first.toTrackerDay(),
                last = last.toTrackerDay(),
                today = today.toTrackerDay(),
                zoneName = remembered.zone,
                onToday = last >= today,
                age = ageOf(chosen.span, first, today),
                canGoNext = first(chosen.span, day.plus(length(chosen.span), DateTimeUnit.DAY)) <= today,
                updatedAt = remembered.syncedAt,
            )
        if (!base.hasCopy) {
            mutableState.value = base
            return
        }
        when (val read = construct.getTimeTracker(chosen.span, first.toString())) {
            is Outcome.Ok -> {
                shown = read.value
                mutableState.value = base.withPeriod(read.value)
            }

            is Outcome.Failed -> {
                mutableState.value =
                    if (read.error == DatabaseConstruct.NOT_SENT) {
                        base
                    } else {
                        mutableState.value.copy(loading = false, failure = read.error)
                    }
            }
        }
    }

    private fun TimeTrackerState.withPeriod(period: TimeTrackerPeriod): TimeTrackerState {
        val tasks = period.tasks.sortedWith(compareBy({ -it.minutes }, { it.name }))
        // A whole list adds up its tasks as the computer's page does; the totals stand in for tasks a folded one lacks.
        val totals = if (tasks.any { it.name == OTHER_TASKS }) period.byActivity else emptyList()
        return copy(
            sent = true,
            totalMinutes = period.totalMinutes,
            sessionCount = period.sessionCount,
            spent = spentRows(tasks, by, period.totalMinutes, totals),
            tasks = tasks,
            activities = activityGroups(tasks, period.activities, totals),
        )
    }

    private companion object {
        const val UNREADABLE = "the copy could not be read"
        const val DAYS_PER_WEEK = 7
        const val NO_TICKET = "No ticket"
        const val SEP = "\u001f"
        const val OTHER_TASKS = "Other tasks"
        const val TICKET_PART = 3
        const val PROJECT_PART = 4
        const val SECONDS_PER_MINUTE = 60L
        val MONTHS = listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")

        fun length(span: TrackerSpan) = if (span == TrackerSpan.WEEK) DAYS_PER_WEEK else 1

        /** The first day of the period: the day, or the Monday of its week. */
        fun first(
            span: TrackerSpan,
            day: LocalDate,
        ): LocalDate =
            if (span == TrackerSpan.WEEK) day.plus(-(day.dayOfWeek.isoDayNumber - 1), DateTimeUnit.DAY) else day

        /** How far back the period that starts on [start] is from the one of [today]. */
        fun ageOf(
            span: TrackerSpan,
            start: LocalDate,
            today: LocalDate,
        ): PeriodAge {
            val current = first(span, today)
            return when {
                start >= current -> PeriodAge.CURRENT
                start == current.plus(-length(span), DateTimeUnit.DAY) -> PeriodAge.PREVIOUS
                else -> PeriodAge.EARLIER
            }
        }

        fun last(
            span: TrackerSpan,
            day: LocalDate,
        ): LocalDate = first(span, day).plus(length(span) - 1, DateTimeUnit.DAY)

        /** A zone the phone does not know is the phone's own: its days will not match, so nothing is found. */
        fun zoneOf(name: String?): TimeZone =
            name?.let { runCatching { TimeZone.of(it) }.getOrNull() } ?: TimeZone.currentSystemDefault()

        fun nameOf(
            task: TrackerTask,
            by: SpentBy,
        ) = when (by) {
            SpentBy.PROJECT -> task.project
            SpentBy.ACTIVITY -> task.activity
            SpentBy.TICKET -> task.ticket.ifEmpty { NO_TICKET }
        }

        /** The tasks added up by [by], the longest first and no ticket last, as the computer's page does. */
        fun spentRows(
            tasks: List<TrackerTask>,
            by: SpentBy,
            total: Int,
            byActivity: List<ActivityTotal> = emptyList(),
        ): List<SpentRow> {
            if (by == SpentBy.ACTIVITY && byActivity.isNotEmpty()) {
                val shares = wholePercents(byActivity.map { it.minutes }, total)
                return byActivity
                    .mapIndexed { index, row -> SpentRow(row.activity, row.minutes, row.tasks, shares[index], "") }
                    .sortedWith(compareBy({ -it.minutes }, { it.name }))
            }
            val groups = tasks.groupBy { nameOf(it, by) }.toList()
            val shares = wholePercents(groups.map { (_, group) -> group.sumOf { it.minutes } }, total)
            return groups
                .mapIndexed { index, (name, group) ->
                    SpentRow(
                        name,
                        group.sumOf { it.minutes },
                        group.size,
                        shares[index],
                        group
                            .map { it.project }
                            .distinct()
                            .singleOrNull()
                            .orEmpty(),
                        if (by ==
                            SpentBy.TICKET
                        ) {
                            group.firstOrNull { it.ticketUrl.isNotEmpty() }?.ticketUrl.orEmpty()
                        } else {
                            ""
                        },
                    )
                }.sortedWith(compareBy({ it.name == NO_TICKET }, { -it.minutes }, { it.name }))
        }

        /**
         * The tasks by the activities of the common list, as the computer's page does: each group and activity in the
         * list's order, with only the activities that have time and only the groups that have one.
         */
        fun activityGroups(
            tasks: List<TrackerTask>,
            catalog: List<TrackerActivity>,
            byActivity: List<ActivityTotal> = emptyList(),
        ): List<ActivityGroup> =
            catalog
                .groupBy { it.group }
                .map { (group, activities) ->
                    ActivityGroup(
                        group,
                        activities.mapNotNull { activity ->
                            val own = tasks.filter { it.activity == activity.name }
                            val total = byActivity.find { it.activity == activity.name }
                            when {
                                total != null -> {
                                    ActivityRow(
                                        name = activity.name,
                                        minutes = total.minutes,
                                        occurrences = total.sessions,
                                        work = own.map { it.name }.distinct(),
                                        review = own.any { it.unclear },
                                    )
                                }

                                own.isEmpty() || byActivity.isNotEmpty() -> {
                                    null
                                }

                                else -> {
                                    ActivityRow(
                                        name = activity.name,
                                        minutes = own.sumOf { it.minutes },
                                        occurrences = own.sumOf { it.sessions },
                                        work = own.map { it.name }.distinct(),
                                        review = own.any { it.unclear },
                                    )
                                }
                            }
                        },
                    )
                }.filter { it.rows.isNotEmpty() }

        fun LocalDate.toTrackerDay() = TrackerDay(year, month.number, day)
    }
}

private fun TrackerDay.toDateOrNull(): LocalDate? = runCatching { LocalDate(year, month, day) }.getOrNull()

/** What the copy remembers, or null when it cannot be read (a damaged file, a full disk). */
@Suppress("TooGenericExceptionCaught")
private suspend fun remembered(
    record: () -> SyncRecord,
    storage: CoroutineDispatcher,
): SyncRecord? =
    try {
        withContext(storage) { record() }
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: Exception) {
        null
    }
