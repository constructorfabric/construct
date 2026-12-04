package cf.construct.mobile.feature.timetracker

import kotlin.math.floor
import kotlin.math.roundToInt

/**
 * Whole percents of [total] for [minutes] that add up to the rounded share of them all: each is rounded down, and the
 * percents left go one by one to the largest fractions, so the rows of a period show 100% together, not 101%.
 */
internal fun wholePercents(
    minutes: List<Int>,
    total: Int,
): List<Int> {
    if (total <= 0) return minutes.map { 0 }
    val exact = minutes.map { it * PERCENT / total }
    val whole = exact.map { floor(it).toInt() }.toMutableList()
    var left = (minutes.sum() * PERCENT / total).roundToInt() - whole.sum()
    for (index in exact.indices.sortedByDescending { exact[it] - floor(exact[it]) }) {
        if (left <= 0) break
        whole[index] += 1
        left -= 1
    }
    return whole
}

private const val PERCENT = 100.0
