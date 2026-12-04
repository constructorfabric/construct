package cf.construct.mobile.core.sync

import kotlin.math.floor
import kotlin.math.roundToInt

/**
 * Whole minutes for [exact] that add up to [total]: each is rounded down, and the minutes left go one by one to the
 * largest fractions, so the rows of a period never show more than its total. With no total, each is rounded.
 */
internal fun wholeMinutes(
    exact: List<Double>,
    total: Int?,
): List<Int> {
    val floors = exact.map { floor(it).toInt() }
    val whole = if (total == null) exact.map { it.roundToInt() }.toMutableList() else floors.toMutableList()
    var left = if (total == null) 0 else total - floors.sum()
    for (index in exact.indices.sortedByDescending { exact[it] - floors[it] }) {
        if (left <= 0) break
        whole[index] += 1
        left -= 1
    }
    return whole
}
