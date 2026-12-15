package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryLink

/** The people of each thing: those who work on it, by the `works_on` links of the copy, the first name first. */
internal fun workersOf(
    facts: List<MemoryFact>,
    links: List<MemoryLink>,
): Map<String, List<MemoryFact>> {
    val persons = facts.filter { it.entityKind == "person" }.associateBy { it.factId }
    return links
        .filter { it.link == WORKS_ON }
        .mapNotNull { link -> persons[link.from]?.takeIf { it.factId != link.to }?.let { link.to to it } }
        .groupBy({ it.first }, { it.second })
        .mapValues { (_, people) -> people.distinctBy { it.factId }.sortedBy { it.displayText().lowercase() } }
}

/** A person as the small mark of a card: the name, its initials and the number that picks the colour. */
internal fun personOf(person: MemoryFact): MemoryPerson {
    val name = person.displayText()
    return MemoryPerson(name, initials(name), shadeOf(name))
}

/** The mark that leads the thing named [name] on its page and in the rows that name it. */
internal fun markOf(name: String): ThingMark = ThingMark(initials(name), shadeOf(name))

/** The first letters of the first two words of [name]. */
fun initials(name: String): String =
    name
        .split(" ")
        .filter { it.isNotEmpty() }
        .take(2)
        .joinToString("") { it.first().uppercase() }

/**
 * A number that depends on [name] alone, for the colour of its mark: the sum of its UTF-16 code units. Public so that
 * the iPhone tints the mark of a tool as Android does.
 */
fun shadeOf(name: String): Int = name.sumOf { it.code }
