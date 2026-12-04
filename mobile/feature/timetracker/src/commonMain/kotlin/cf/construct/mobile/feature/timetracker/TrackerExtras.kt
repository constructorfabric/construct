package cf.construct.mobile.feature.timetracker

/**
 * What the Tracker page shows that neither the phone nor the computer holds yet: the Plan's goals and tasks, the
 * details of a ticket, and the time per app, chat and website. A build that has none passes `null` and the page hides
 * these parts, until the computer sends them. Debug builds fill them with sample data.
 */
data class TrackerExtras(
    val plan: PlanState? = null,
    /** The details of tickets by their id. */
    val tickets: Map<String, TicketDetails> = emptyMap(),
    val unread: UnreadTime? = null,
)

/** A goal of the day or the week, and how far it is, in whole percent. */
data class PlanGoal(
    val text: String,
    val percent: Int,
)

/** The four places of a plan, as the computer's Eisenhower matrix names them. */
enum class Quadrant { DO, SCHEDULE, DELEGATE, DROP }

data class PlanTask(
    val title: String,
    val project: String,
    /** When it is due, in words: "Today 15:00", "Overdue · Mon". */
    val whenText: String,
    val quadrant: Quadrant,
    val done: Boolean = false,
    val overdue: Boolean = false,
)

/** The plan of the day and of the week. */
data class PlanState(
    val dayGoals: List<PlanGoal> = emptyList(),
    val weekGoals: List<PlanGoal> = emptyList(),
    val dayTasks: List<PlanTask> = emptyList(),
    val weekTasks: List<PlanTask> = emptyList(),
)

data class TicketComment(
    val who: String,
    val ago: String,
    val text: String,
)

/** A ticket as its tracker shows it: its fields, its description and its comments. */
data class TicketDetails(
    val id: String,
    val title: String,
    val project: String,
    val priority: String,
    val type: String,
    val state: String,
    val assignee: String,
    val subsystem: String,
    val fixVersions: String,
    val estimation: String,
    val spent: String,
    val reporter: String,
    val created: String,
    val updated: String,
    val tags: List<String> = emptyList(),
    val description: String = "",
    val comments: List<TicketComment> = emptyList(),
)

enum class UnreadKind { APP, CHAT, SITE }

/** The time an app, a chat or a website was in front: what Construct cannot read, only how long. */
data class UnreadItem(
    val kind: UnreadKind,
    val name: String,
    /** The messenger of a chat, or empty. */
    val via: String = "",
    val minutes: Int,
)

data class UnreadTime(
    val active: List<UnreadItem> = emptyList(),
    val passive: List<UnreadItem> = emptyList(),
)
