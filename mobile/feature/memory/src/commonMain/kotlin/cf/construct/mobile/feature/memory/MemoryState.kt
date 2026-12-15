package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact

/** The two halves of the profile, as the computer's Memory page has them. A thing with no space counts as work. */
enum class MemorySpace { WORK, PERSONAL }

/** How a due day stands against today. */
enum class DueTone { OVERDUE, SOON, LATER }

/** The unit of [Ago]: how long ago a thing changed, in the words of the computer's page. */
enum class AgoUnit { NOW, MINUTES, HOURS, YESTERDAY, DAYS, LAST_WEEK, WEEKS, DATE }

/**
 * How long ago a thing changed. [count] belongs to minutes, hours, days and weeks, [date] (`YYYY-MM-DD`) to
 * [AgoUnit.DATE].
 */
data class Ago(
    val unit: AgoUnit,
    val count: Int = 0,
    val date: String? = null,
)

/** A tab: one kind of thing, of Work and Personal together, with how many things of it there are. */
data class MemoryTab(
    /**
     * The kind by its registered name on the computer (`project`, `person`, ...), or [PERSONAL_PEOPLE] for the persons
     * of Personal.
     */
    val kind: String,
    val count: Int,
)

/** The time the Time tracker counted for a thing in whole minutes, each week on its own. */
data class TrackedWeeks(
    val thisWeek: Int,
    val lastWeek: Int,
)

/** A thing a counted one is linked to through the tasks, with the time of those tasks; [id] opens its page. */
data class TrackedLink(
    /** The id of the thing's page, or null when it has none ("Not classified"). */
    val id: String?,
    val name: String,
    val minutes: Int,
)

/** The things of one [kind] a counted thing is linked to, the longest first; [more] counts those not listed. */
data class TrackedLinks(
    /** `project`, `product` or `activity`. */
    val kind: String,
    val links: List<TrackedLink>,
    val more: Int = 0,
)

/** What a card shows of a thing only the Time tracker knows: its longest tasks and the things it is linked to. */
data class TrackedPeek(
    /** Task names, each once, the longest first. */
    val tasks: List<String>,
    /** How many more tasks the page has. */
    val moreTasks: Int,
    val linked: List<TrackedLinks>,
)

/** A person who works on a thing, as the round mark on its card. */
data class MemoryPerson(
    val name: String,
    /** The first letters of the first two words of the name. */
    val initials: String,
    /** A number the name decides, for the colour of the mark: the same name always gets the same colour. */
    val shade: Int,
)

/** One card of the list: a thing, with what the card shows of it. */
data class MemoryRow(
    val id: String,
    val kind: String,
    val name: String,
    /** The status of the thing, or what a person does; empty when it has none. */
    val status: String,
    /** When the thing, or something it owns, last changed (RFC 3339), and the same as words. */
    val changedAt: String,
    val changed: Ago?,
    /** The last step finished on the thing: the newest done action it owns; null when none is done. */
    val lastWorked: String? = null,
    /** Up to two lines of the thing's profile, kept for a thing with no [lastWorked]; empty otherwise. */
    val keyFacts: List<PageRow> = emptyList(),
    /** The people who work on the thing, by name, the first few. */
    val people: List<MemoryPerson> = emptyList(),
    /** How many more people work on the thing than [people] lists. */
    val morePeople: Int = 0,
    /** The time the Time tracker counted for the thing; null for a thing it did not count. */
    val weeks: TrackedWeeks? = null,
    /** Set for a thing only the Time tracker knows: it has no profile entry, so the row shows its tasks. */
    val peek: TrackedPeek? = null,
    /** Whether only the Time tracker knows the thing. */
    val trackerOnly: Boolean = false,
    /** The tools that taught the profile the thing, as its page words them, the most first; the first few. */
    val tools: List<String> = emptyList(),
)

/** The cards of one kind that the list shows together under the name of the kind. */
data class MemorySection(
    val kind: String,
    val rows: List<MemoryRow>,
)

/** Everything the Memory screen shows, in one immutable value. */
data class MemoryState(
    val loading: Boolean = true,
    /** Every thing of the copy, as the copy holds it. */
    val facts: List<MemoryFact> = emptyList(),
    /** Why the last load failed, or null. */
    val failure: String? = null,
    /** The tabs, in the order of the design; a kind with no thing has none. */
    val tabs: List<MemoryTab> = emptyList(),
    /** The tab the person chose to see alone, or null for every tab. */
    val kind: String? = null,
    val search: String = "",
    /**
     * The things of the chosen kind, or of every kind, whose name, summary or status holds [search]: one section per
     * kind in the order of [tabs], the things of a section in the order of their names. A kind with no match has none.
     */
    val sections: List<MemorySection> = emptyList(),
    /** Whether the copy was read without a failure and holds no thing at all: nothing is learned yet. */
    val nothingLearned: Boolean = false,
    /**
     * The pages the person opened, the first one opened from the list first and the one on top last, so that a
     * navigation stack can draw each. Read-only: they have no Forget and no edit.
     */
    val pages: List<ThingPage> = emptyList(),
    /** The thing under [page], or null when the list is under it or no page is open. */
    val below: PageBelow? = null,
    /**
     * How many open items of every thing of the profile are past their due day, listed or not: the count on the
     * Memory tab.
     */
    val overdue: Int = 0,
) {
    /** The page on top, or null for the list. */
    val page: ThingPage? get() = pages.lastOrNull()

    /** Every card of [sections], in order. */
    val rows: List<MemoryRow> get() = sections.flatMap { it.rows }

    /** How many things there are, of every kind: what the search box says it searches. */
    val total: Int get() = tabs.sumOf { it.count }
}
