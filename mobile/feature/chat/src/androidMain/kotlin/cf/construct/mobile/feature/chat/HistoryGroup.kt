package cf.construct.mobile.feature.chat

import cf.construct.mobile.core.model.ConversationSummary
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.DateTimeParseException

/** The groups the history is in, from the newest. [label] is the header over the group. */
internal enum class HistoryGroup(
    val label: String,
) {
    TODAY("Today"),
    YESTERDAY("Yesterday"),
    PREVIOUS_WEEK("Previous 7 days"),
    EARLIER("Earlier"),
}

/** The chats by the group of their day, each group in the order the chats came in; a group with none is left out. */
internal fun historyGroups(
    conversations: List<ConversationSummary>,
    today: LocalDate = LocalDate.now(),
): List<Pair<HistoryGroup, List<ConversationSummary>>> =
    HistoryGroup.entries.mapNotNull { group ->
        conversations
            .filter { historyGroup(it.time, today) == group }
            .takeIf { it.isNotEmpty() }
            ?.let { group to it }
    }

/** Where [time] falls from [today]: the week stops short of the day a week ago, which a weekday name would not tell. */
internal fun historyGroup(
    time: String,
    today: LocalDate = LocalDate.now(),
): HistoryGroup {
    val date = dayOf(time) ?: return HistoryGroup.EARLIER
    return when {
        date >= today -> HistoryGroup.TODAY
        date == today.minusDays(1) -> HistoryGroup.YESTERDAY
        date > today.minusDays(DAYS_IN_WEEK) -> HistoryGroup.PREVIOUS_WEEK
        else -> HistoryGroup.EARLIER
    }
}

/** The day of a row: its name for the two latest groups and the weekday for the week, else the date. */
internal fun chatDate(
    time: String,
    today: LocalDate = LocalDate.now(),
): String {
    val date = dayOf(time) ?: return time
    return when (historyGroup(time, today)) {
        HistoryGroup.TODAY -> "Today"
        HistoryGroup.YESTERDAY -> "Yesterday"
        HistoryGroup.PREVIOUS_WEEK -> date.format(chatWeekdayFormat)
        HistoryGroup.EARLIER -> date.format(if (date.year == today.year) chatDateFormat else chatDateYearFormat)
    }
}

private fun dayOf(time: String): LocalDate? =
    try {
        Instant.parse(time).atZone(ZoneId.systemDefault()).toLocalDate()
    } catch (_: DateTimeParseException) {
        null
    }

private val chatDateFormat = DateTimeFormatter.ofPattern("d MMM")
private val chatDateYearFormat = DateTimeFormatter.ofPattern("d MMM yyyy")
private val chatWeekdayFormat = DateTimeFormatter.ofPattern("EEEE")
private const val DAYS_IN_WEEK = 7L
