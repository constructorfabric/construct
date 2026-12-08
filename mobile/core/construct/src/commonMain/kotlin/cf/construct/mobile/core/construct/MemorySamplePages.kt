package cf.construct.mobile.core.construct

import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryLearned
import cf.construct.mobile.core.model.MemoryLink
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.time.Duration.Companion.days
import kotlin.time.Instant

/**
 * What the example profile adds to three of its things so that their pages are as full as the design's pages for a
 * project, a person and a company: an open action and a question for the project, the things each one is linked to,
 * and the tools that taught the profile each of them.
 */
internal object MemorySamplePages {
    private const val PROJECT = "p-q1-roadmap"
    private const val PERSON = "c-maria"
    private const val COMPANY = "co-recallio"
    private const val DAY_LENGTH = 10

    /** The open action and the question of the project, as owned by it. */
    fun facts(now: Instant): List<MemoryFact> =
        listOf(
            MemoryFact(
                "$PROJECT-deck",
                "commitment",
                "commitment",
                buildJsonObject {
                    put("text", "Draft the roadmap deck")
                    put("done", false)
                    put("kind", "action")
                    put("due", (now + 10.days).toString().take(DAY_LENGTH))
                },
                (now - 8.days).toString(),
                space = "work",
                owner = PROJECT,
            ),
            MemoryFact(
                "$PROJECT-question",
                "question",
                "question",
                buildJsonObject {
                    put("text", "Is mobile in Q1 or Q2?")
                    put("asked_at", (now - 7.days).toString().take(DAY_LENGTH))
                },
                (now - 7.days).toString(),
                space = "work",
                owner = PROJECT,
            ),
        )

    val links: List<MemoryLink> =
        listOf(
            related(PROJECT, "p-onboarding"),
            related(PROJECT, "p-glasshouse-beta"),
            related(PROJECT, "p-mobile"),
            related(PROJECT, "a-roadmap"),
            MemoryLink(PERSON, "member_of", "t-browser", JsonObject(emptyMap())),
            related(PERSON, PROJECT),
            related(PERSON, "a-planning"),
            related(COMPANY, "pr-browser"),
            related(COMPANY, "p-permissions"),
        )

    val learned: List<MemoryLearned> =
        listOf(
            MemoryLearned(PROJECT, "Outlook", count = 4),
            MemoryLearned(PROJECT, "MS PowerPoint", count = 2),
            MemoryLearned(PERSON, "Zulip", count = 96),
            MemoryLearned(PERSON, "Outlook", count = 14),
            MemoryLearned(COMPANY, "Zoom", count = 4),
            MemoryLearned(COMPANY, "Chrome", count = 9),
        )

    private fun related(
        from: String,
        to: String,
    ) = MemoryLink(from, "related_to", to, JsonObject(emptyMap()))
}
