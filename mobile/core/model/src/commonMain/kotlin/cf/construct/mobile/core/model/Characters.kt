package cf.construct.mobile.core.model

/** Whether the character at [index] is the second half of a surrogate pair. */
private fun String.isPairedLow(index: Int): Boolean =
    this[index].isLowSurrogate() && index > 0 && this[index - 1].isHighSurrogate()

/** The number of Unicode characters, as the service counts them: a surrogate pair is one. */
fun String.countCharacters(): Int = indices.count { !isPairedLow(it) }

/** The first [count] Unicode characters, never ending between the halves of a surrogate pair. */
fun String.takeCharacters(count: Int): String {
    var seen = 0
    for (index in indices) {
        if (isPairedLow(index)) continue
        if (seen == count) return substring(0, index)
        seen++
    }
    return this
}
