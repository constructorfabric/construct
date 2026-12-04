package cf.construct.mobile.feature.timetracker

import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask

/** What the person can do on the page, so that the screen needs no state holder. The page changes nothing else. */
class TimeTrackerActions(
    val onSpan: (TrackerSpan) -> Unit,
    val onBy: (SpentBy) -> Unit,
    val onPrevious: () -> Unit,
    val onNext: () -> Unit,
    val onToday: () -> Unit,
    val onPick: (TrackerDay) -> Unit,
    /** Opens the sessions of a row of the time spent. */
    val onOpenRow: (String) -> Unit = {},
    /** Opens the sessions of a task. */
    val onOpenTask: (TrackerTask) -> Unit = {},
    val onCloseSessions: () -> Unit = {},
)
