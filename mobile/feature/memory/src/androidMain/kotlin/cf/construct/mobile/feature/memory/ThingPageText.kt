package cf.construct.mobile.feature.memory

/** The mark under an item of a page: when a done one was done, its due words otherwise, none with no day. */
internal fun commitmentMark(
    item: PageCommitment,
    todayYear: Int,
): String? =
    when {
        item.doneToday -> "Done today"
        item.done -> listOfNotNull("Done", item.doneOn?.let { shortDay(it, todayYear) }).joinToString(" ")
        item.due == null -> null
        else -> dueMarkText(item.due, item.dueInDays ?: 0, item.tone, todayYear)
    }

/** The kind as the title of a section's page: a person is a colleague at work. */
internal fun kindLabel(
    kind: String,
    space: MemorySpace,
): String =
    when (kind) {
        "project" -> "Project"
        "product" -> "Product"
        "activity" -> "Activity"
        "team" -> "Team"
        "competitor" -> "Competitor"
        "person" -> if (space == MemorySpace.WORK) "Colleague" else "Person"
        "customer" -> "Customer"
        "partner" -> "Partner"
        else -> kind
    }

/** Where a tool taught the profile a thing: "editor · 3 times". */
internal fun learnedText(item: PageLearned): String =
    "${item.tool} · ${if (item.count == 1L) "once" else "${item.count} times"}"

/** How many times a tool taught the profile a thing: "once", "3 times". */
internal fun learnedCount(item: PageLearned): String = if (item.count == 1L) "once" else "${item.count} times"
