package cf.construct.mobile.core.construct

import cf.construct.mobile.core.model.RunStatus
import cf.construct.mobile.core.model.STATE_CLOSED
import cf.construct.mobile.core.model.StepKind
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionAsk
import cf.construct.mobile.core.model.SuggestionChoice
import cf.construct.mobile.core.model.SuggestionFact
import cf.construct.mobile.core.model.SuggestionRun
import cf.construct.mobile.core.model.SuggestionStep
import cf.construct.mobile.core.model.SuggestionSteps
import cf.construct.mobile.core.model.SuggestionTask

/**
 * Suggestions for previews, tests and a build that has no computer: one of each of the three lists. The times are fixed
 * on purpose: a test or a preview that shows "how long ago" pins its own clock, so the samples never age.
 */
object SuggestionSample {
    private val doIt =
        SuggestionChoice("do_it", "Do it", "Construct writes the answer and sends nothing until you say so.")
    private val createTask = SuggestionChoice("create_task", "Create task", "Adds the work to your tracker.")
    private val addItem = SuggestionChoice("add_item", "Add as my item", "Keeps it in Memory as your own item.")
    private val dismiss = SuggestionChoice("dismiss", "Dismiss", "Puts the suggestion away.")

    val newOne =
        Suggestion(
            id = "s-pricing",
            ask = SuggestionAsk.REQUEST,
            from = "Maria Ivanova",
            what = "Send the updated pricing deck",
            line = "Can you send me the updated pricing deck before Friday?",
            source = "Slack",
            time = "2026-01-03T08:40:00Z",
            quote = "Can you send me the updated pricing deck before Friday? The partner call is on Monday.",
            choices = listOf(doIt, createTask, addItem, dismiss),
            facts = listOf(SuggestionFact("Project", "Atlas")),
        )

    val inProgress =
        Suggestion(
            id = "s-invoice",
            ask = SuggestionAsk.IDEA,
            what = "Reply to the invoice question from Finance",
            line = "Finance asked which cost centre the March invoice belongs to.",
            source = "Mail",
            time = "2026-01-03T07:15:00Z",
            choices = listOf(doIt, dismiss),
            run =
                SuggestionRun(
                    status = RunStatus.RUNNING,
                    option = "do_it",
                    skills = listOf("mail"),
                    sessionBegan = true,
                ),
        )

    /** What the run of [inProgress] has done so far. */
    val steps: SuggestionSteps =
        listOf(
            StepKind.TEXT to "I will find the invoice and the cost centre it belongs to.",
            StepKind.TOOL to "Reading notes/finance.md",
            StepKind.TOOL to "Searching for cost centre",
            StepKind.TEXT to "The March invoice is for the Atlas project, cost centre 4100.",
            StepKind.REPLY to "",
            StepKind.TOOL to "Reading drafts/invoice-reply.md",
            StepKind.TOOL to "Writing drafts/invoice-reply.md",
        ).mapIndexed { index, (kind, text) -> SuggestionStep(index + 1, kind, text) }
            .let { SuggestionSteps(running = true, session = "sample", last = it.size, entries = it) }

    val done =
        Suggestion(
            id = "s-review",
            ask = SuggestionAsk.REQUEST,
            from = "Tobias Brandt",
            what = "Review the release notes",
            line = "Please review the release notes for 2.4.",
            source = "GitHub",
            time = "2026-01-02T16:20:00Z",
            state = STATE_CLOSED,
            choices = listOf(createTask, dismiss),
            task = SuggestionTask("ATL-14", "https://tracker.example/ATL-14"),
            run =
                SuggestionRun(
                    status = RunStatus.DONE,
                    option = "create_task",
                    message = "Created ATL-14 in your tracker.",
                    sessionBegan = true,
                ),
        )

    /** The newest first, as the computer lists them. */
    val all: List<Suggestion> = listOf(newOne, inProgress, done)

    /** [count] new suggestions, for the badge that says how many are new. */
    fun manyNew(count: Int): List<Suggestion> =
        List(count) { newOne.copy(id = "s-new-${it + 1}", what = "Send the pricing deck, copy ${it + 1}") }
}
