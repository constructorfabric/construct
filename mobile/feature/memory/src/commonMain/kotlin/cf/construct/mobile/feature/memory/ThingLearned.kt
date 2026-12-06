package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryLearned

/** The plain words for the ids of the tools that write to the profile, as the computer's page lists them. */
private val toolWords: Map<String, String> = mapOf("mcp.manage_facts" to "AI tool")

/** A tool id is a raw one when it is a dotted or snake-case identifier: "mcp.manage_facts", not "Claude Code". */
private val rawId = Regex("[a-z0-9]+([._-][a-z0-9]+)+")

/** Where tools taught the profile a thing: a raw tool id is worded when known and left out when not. */
internal fun learnedFrom(learned: List<MemoryLearned>): List<PageLearned> =
    learned
        .mapNotNull { item ->
            val tool = if (rawId.matches(item.tool)) toolWords[item.tool] else item.tool
            tool?.let { it to item.count }
        }.groupBy({ it.first }, { it.second })
        .map { (tool, counts) -> PageLearned(tool, counts.sum()) }
