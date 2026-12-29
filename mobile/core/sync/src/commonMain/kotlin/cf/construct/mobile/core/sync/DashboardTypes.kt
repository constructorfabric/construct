package cf.construct.mobile.core.sync

import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.DashboardUpdate
import cf.construct.mobile.core.model.TimeTrackerPeriod
import kotlinx.serialization.json.JsonObject

/** The numbers of one widget over a day or a week. */
internal const val NUMBERS_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.dashboard.numbers.v1~"

/** The page the widgets are on, and the zone its days are in: one object. */
internal const val PAGE_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.dashboard.page.v1~"

/** The Time tracker over a day or a week. */
internal const val PERIOD_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.tracker.period.v1~"

/** The sessions behind a period of the Time tracker. */
internal const val SESSIONS_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.tracker.sessions.v1~"

/** A share of the whole tasks of a period that folds some of them. */
internal const val TASKS_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.tracker.tasks.v1~"

/** The dashboard of the computer: the numbers of its widgets, the page they are on, and the Time tracker. */
internal class Dashboard(
    private val copy: CopyStore,
) : SyncType {
    override val id = NUMBERS_TYPE

    override val step = SyncStep.DASHBOARD

    override fun counts(one: SyncedObject) = dashboardNumbers(one.body) != null

    override fun keptToken(): String? = copy.syncRecord().dashboardToken

    override fun read(
        objects: List<SyncedObject>,
        more: TypeReader,
    ): () -> Unit {
        val numbers = objects.mapNotNull { dashboardNumbers(it.body) }
        val page = more.beside(PAGE_TYPE).firstOrNull()?.body ?: throw Cut()
        val zone = page.text("zone") ?: throw Cut()
        val document = (page["document"] as? JsonObject)?.let(::dashboardDocument)
        val update = DashboardUpdate(more.token, zone, document, numbers, tracker(more))
        more.progress(numbers.size, numbers.size, done = true)
        return { copy.replaceDashboard(update) }
    }

    /** Each day and week of the Time tracker, with the sessions behind it and its whole list of tasks. */
    private fun tracker(more: TypeReader): List<TimeTrackerPeriod> {
        val periods = more.beside(PERIOD_TYPE).mapNotNull { timeTrackerPeriod(it.body) }
        val behind = more.beside(SESSIONS_TYPE).mapNotNull { trackerSessions(it.body) }.toMap()
        val parts = more.beside(TASKS_TYPE).mapNotNull { trackerTaskPart(it.body) }
        return periods.map { period ->
            val withSessions = behind[period.span to period.start]?.let { period.copy(sessions = it) } ?: period
            withSessions.withWholeTasks(parts)
        }
    }
}
