package cf.construct.mobile.feature.memory

import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale

private val tabLabels: Map<String, String> =
    mapOf(
        "project" to "Projects",
        "product" to "Products",
        "activity" to "Activities",
        "team" to "Teams",
        "competitor" to "Competitors",
        "customer" to "Customers",
        "partner" to "Partners",
        "identity" to "Identity",
        "role" to "Roles",
        "skill" to "Skills",
        "preference" to "Preferences",
    )

/** The label of a tab, as the computer's Memory page words it: a person is a colleague at work. */
internal fun tabLabel(
    kind: String,
    space: MemorySpace,
): String =
    when (kind) {
        "person" -> if (space == MemorySpace.WORK) "Colleagues" else "People"
        else -> tabLabels[kind] ?: otherKindLabel(kind)
    }

/** The label of a kind the page has no word for: its name in plain words, with an "s" unless it ends in one. */
private fun otherKindLabel(kind: String): String {
    val noun = fieldName(kind)
    return if (noun.endsWith("s")) noun else noun + "s"
}

internal fun spaceLabel(space: MemorySpace): String = if (space == MemorySpace.WORK) "Work" else "Personal"

/** What the search box says it searches: "Search 42 things Construct knows". */
internal fun searchHint(total: Int): String = "Search $total ${if (total == 1) "thing" else "things"} Construct knows"

/** The line under "Nothing found": what was searched for, or that Construct has nothing here. */
internal fun nothingFoundText(search: String): String {
    val text = search.trim()
    return if (text.isEmpty()) {
        "Construct has forgotten everything here."
    } else {
        "Construct doesn’t know anything about “$text” yet."
    }
}

/** The label of a section: its kind and how many things it lists, "Projects · 9". */
internal fun sectionLabel(
    kind: String,
    space: MemorySpace,
    count: Int,
): String = "${tabLabel(kind, space)} · $count"

/** "2 h ago", "Yesterday", "Last week". */
internal fun agoText(ago: Ago): String =
    when (ago.unit) {
        AgoUnit.NOW -> "Just now"
        AgoUnit.MINUTES -> "${ago.count} min ago"
        AgoUnit.HOURS -> "${ago.count} h ago"
        AgoUnit.YESTERDAY -> "Yesterday"
        AgoUnit.DAYS -> "${ago.count} days ago"
        AgoUnit.LAST_WEEK -> "Last week"
        AgoUnit.WEEKS -> "${ago.count} weeks ago"
        AgoUnit.DATE -> ago.date?.let(::dayText).orEmpty()
    }

/** A `YYYY-MM-DD` day as "23 Nov 2025". */
internal fun dayText(day: String): String =
    runCatching {
        LocalDate
            .parse(
                day,
            ).format(DateTimeFormatter.ofPattern("d MMM yyyy", Locale.ENGLISH))
    }.getOrDefault(day)

/** A day as "23 Nov", with the year when it is not the year of [today]'s: "23 Nov 2025". */
internal fun shortDay(
    day: String,
    todayYear: Int,
): String =
    runCatching {
        val date = LocalDate.parse(day)
        date.format(DateTimeFormatter.ofPattern(if (date.year == todayYear) "d MMM" else "d MMM yyyy", Locale.ENGLISH))
    }.getOrDefault(day)

/** How a due day stands, in words: "Overdue · was due 23 Nov", "Due today", "Due in 2 days · 12 Jan", "Due 3 Feb". */
internal fun dueMarkText(
    due: String,
    days: Int,
    tone: DueTone?,
    todayYear: Int,
): String {
    val dayWords = shortDay(due, todayYear)
    return when {
        tone == DueTone.OVERDUE -> "Overdue · was due $dayWords"
        days == 0 -> "Due today"
        days == 1 -> "Due tomorrow"
        tone == DueTone.SOON -> "Due in $days days · $dayWords"
        else -> "Due $dayWords"
    }
}
