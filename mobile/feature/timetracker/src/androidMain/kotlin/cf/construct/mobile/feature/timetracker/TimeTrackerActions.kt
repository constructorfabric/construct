package cf.construct.mobile.feature.timetracker

import cf.construct.mobile.core.model.TrackerSpan

/** What the person can do on the page, so that the screen needs no state holder. The page changes nothing else. */
class TimeTrackerActions(
    val onSpan: (TrackerSpan) -> Unit,
    val onBy: (SpentBy) -> Unit,
    val onPrevious: () -> Unit,
    val onNext: () -> Unit,
    val onToday: () -> Unit,
    val onPick: (TrackerDay) -> Unit,
    /** Lists only the tasks of a row of the time spent; the same row again, or null, lists them all. */
    val onOnly: (String?) -> Unit = {},
)
