package cf.construct.mobile.core.sync

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlin.test.Test
import kotlin.test.assertEquals

class SyncTaskPartsTest {
    private fun json(text: String) = Json.parseToJsonElement(text).jsonObject

    private fun task(
        name: String,
        minutes: Double,
    ) = """{"name":"$name","product":"","activity":"Planning","ticket":"No ticket","project":"Atlas",
        "minutes":$minutes,"session_count":1}"""

    private val folded =
        timeTrackerPeriod(
            json(
                """{"kind":"tracker","period":"week","start":"2026-11-30","answer":{"total_minutes":30,
                "session_count":3,"tasks":[${task("Plan", 10.4)},${task("Other tasks", 19.6)}]}}""",
            ),
        )!!

    private fun part(
        part: Int,
        vararg tasks: String,
    ) = trackerTaskPart(
        json(
            """{"kind":"tracker-tasks","period":"week","start":"2026-11-30","part":$part,"parts":2,
            "tasks":[${tasks.joinToString(",")}]}""",
        ),
    )!!

    @Test
    fun everyPartOfThePeriodReplacesItsFoldedListWithoutTasksOfNoMinuteAndTheMinutesStillAddUp() {
        val parts =
            listOf(part(1, task("Size", 9.8), task("Peek", 0.0)), part(0, task("Plan", 10.4), task("Mail", 9.8)))
        val whole = folded.withWholeTasks(parts)

        assertEquals(listOf("Plan", "Mail", "Size"), whole.tasks.map { it.name })
        assertEquals(30, whole.tasks.sumOf { it.minutes })
    }

    @Test
    fun aPeriodMissingAPartKeepsItsFoldedList() {
        assertEquals(folded, folded.withWholeTasks(listOf(part(0, task("Plan", 10.4)))))
        assertEquals(folded, folded.withWholeTasks(emptyList()))
    }
}
