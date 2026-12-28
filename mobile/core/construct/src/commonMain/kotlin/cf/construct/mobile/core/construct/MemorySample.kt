package cf.construct.mobile.core.construct

import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.MemoryLearned
import cf.construct.mobile.core.model.MemoryLink
import kotlinx.datetime.DateTimeUnit
import kotlinx.datetime.LocalDate
import kotlinx.datetime.TimeZone
import kotlinx.datetime.plus
import kotlinx.datetime.toLocalDateTime
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.time.Duration
import kotlin.time.Duration.Companion.days
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Instant

/**
 * An example profile with the data of the mobile design prototype: eight kinds of things for work and three for
 * personal life, each with its summary, profile lines, decisions, open and done items, metrics, questions, the people
 * who work on it, the things it is related to and the tools it was learned from. Days are counted from today, as the
 * prototype counts them. It is for the screenshot tours and the design reviews of the debug builds, behind
 * [FakeConstruct.useExampleProfile] and [FakeConstruct.exampleProfile]; no release build reaches it.
 */
internal object MemorySample {
    /** The version the example profile reports. */
    const val VERSION = 8L

    /** The example profile as it stands at [now] in [zone]: every thing was learned the [SampleThing.age] before it. */
    fun profile(
        now: Instant,
        zone: TimeZone,
    ): MemoryFacts {
        val today = now.toLocalDateTime(zone).date
        val things = workThings + personalThings
        val facts = things.flatMap { it.facts(now, today) }
        return MemoryFacts(facts, VERSION, links(things, today), things.flatMap { it.learned() })
    }

    /** Who works on what, with their task; then one link for each related pair that no link joins yet. */
    private fun links(
        things: List<SampleThing>,
        today: LocalDate,
    ): List<MemoryLink> {
        val working =
            things.flatMap { thing ->
                thing.working.map { work ->
                    val fields =
                        buildJsonObject {
                            put("task", work.task)
                            put("since", today.after(work.since).toString())
                            work.ticket?.let { put("ticket", it) }
                        }
                    MemoryLink(work.who, WORKS_ON, thing.id, fields)
                }
            }
        val joined = working.map { setOf(it.from, it.to) }.toMutableSet()
        val related =
            things.flatMap { thing ->
                thing.related.mapNotNull { other ->
                    if (joined.add(setOf(thing.id, other))) {
                        MemoryLink(thing.id, "related_to", other, JsonObject(emptyMap()))
                    } else {
                        null
                    }
                }
            }
        return working + related
    }
}

private const val WORKS_ON = "works_on"

/** A profile line whose value is a day this many days from today, written as the prototype writes it ("19 Jan"). */
private const val DAY_MARK = "@day:"

private fun inDays(days: Int) = "$DAY_MARK$days"

private val monthNames = listOf("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")

private fun LocalDate.shown(): String = "$day ${monthNames[month.ordinal]}"

private fun LocalDate.after(days: Int): LocalDate = plus(days, DateTimeUnit.DAY)

/** The profile line as shown on [today]: a day written with [inDays] becomes that day. */
private fun String.on(today: LocalDate): String =
    if (startsWith(DAY_MARK)) today.after(removePrefix(DAY_MARK).toInt()).shown() else this

/** An open item due [due] days from today, or a done one finished [done] days from today, with its other fields. */
private class SampleItem(
    val text: String,
    val due: Int?,
    val done: Int?,
    val extra: List<Pair<String, String>>,
)

private fun due(
    text: String,
    days: Int,
    vararg extra: Pair<String, String>,
) = SampleItem(text, days, null, extra.toList())

private fun done(
    text: String,
    days: Int,
    vararg extra: Pair<String, String>,
) = SampleItem(text, null, days, extra.toList())

private class SampleDecision(
    val at: Int,
    val who: String,
    val text: String,
    val source: String,
)

private class SampleQuestion(
    val text: String,
    val who: String,
    val at: Int,
    val answer: String = "",
)

private class SampleMetric(
    val label: String,
    val value: String,
    val note: String,
)

private class SampleWork(
    val who: String,
    val task: String,
    /** The day they started, in days from today. */
    val since: Int,
    val ticket: String? = null,
)

private class SampleThing(
    val id: String,
    val kind: String,
    val name: String,
    val status: String,
    val age: Duration,
    val line: String,
    val summary: String = "",
    val details: List<Pair<String, String>> = emptyList(),
    val decisions: List<SampleDecision> = emptyList(),
    val actions: List<SampleItem> = emptyList(),
    val promises: List<SampleItem> = emptyList(),
    val followUps: List<SampleItem> = emptyList(),
    val metrics: List<SampleMetric> = emptyList(),
    val questions: List<SampleQuestion> = emptyList(),
    val working: List<SampleWork> = emptyList(),
    val related: List<String> = emptyList(),
    val sources: List<Pair<String, Int>> = emptyList(),
    val space: String = "work",
) {
    fun learned(): List<MemoryLearned> = sources.map { (tool, count) -> MemoryLearned(id, tool, count.toLong()) }

    fun facts(
        now: Instant,
        today: LocalDate,
    ): List<MemoryFact> {
        val stored = now - age
        val thing =
            MemoryFact(
                id,
                kind,
                kind,
                buildJsonObject {
                    put("name", name)
                    // A person has no status: what they do is the line under their name.
                    put(if (kind == "person") "profession" else "status", status)
                    put("summary", summary.ifEmpty { line })
                    put("description", line)
                    details.forEach { (label, value) -> put(label.lowercase().replace(' ', '_'), value.on(today)) }
                },
                stored.toString(),
                space = space,
            )
        val items =
            listOf("action" to actions, "promise" to promises, "follow-up" to followUps).flatMap { (kind, list) ->
                list.mapIndexed { index, item ->
                    // A done item is stored on the day it was finished, never after the thing, so the newest one is
                    // the last step.
                    val at = item.done?.let { minOf(stored - 1.minutes, now + it.days) } ?: (stored - 2.minutes)
                    commitment("$id-$kind-$index", kind, item, at, today)
                }
            }
        val notes =
            decisions.mapIndexed { index, decision ->
                owned("$id-decision-$index", "decision", stored - (index + 1).minutes) {
                    put("text", decision.text)
                    put("date", today.after(decision.at).toString())
                    put("who", decision.who)
                    put("source", decision.source)
                }
            } +
                questions.mapIndexed { index, question ->
                    owned("$id-question-$index", "question", stored - (index + 1).minutes) {
                        put("text", question.text)
                        put("asked_at", today.after(question.at).toString())
                        put("who", question.who)
                        if (question.answer.isNotEmpty()) put("answer", question.answer)
                    }
                } +
                metrics.mapIndexed { index, metric ->
                    owned("$id-metric-$index", "metric", stored - (index + 1).minutes) {
                        put("label", metric.label)
                        put("value", metric.value)
                        put("note", metric.note)
                    }
                }
        return listOf(thing) + items + notes
    }

    private fun commitment(
        factId: String,
        kind: String,
        item: SampleItem,
        at: Instant,
        today: LocalDate,
    ): MemoryFact =
        owned(factId, "commitment", at) {
            put("text", item.text)
            put("kind", kind)
            item.due?.let { put("due", today.after(it).toString()) }
            if (item.done != null) put("done", true)
            item.extra.forEach { (key, value) -> put(key, value) }
        }

    private fun owned(
        factId: String,
        kind: String,
        at: Instant,
        fields: JsonObjectBuilder.() -> Unit,
    ) = MemoryFact(factId, kind, kind, buildJsonObject(fields), at.toString(), space = space, owner = id)
}

private val workThings: List<SampleThing> =
    listOf(
        SampleThing(
            "p-onboarding",
            "project",
            "Construct onboarding",
            "Active",
            2.hours,
            "First-run chat that connects tools and builds the user’s plan, tracker and projects.",
            summary =
                "You are designing the first-run experience of Construct: a chat that asks which tools the " +
                    "user works with, connects them, reads recent work and hands over three starting points " +
                    "(My plan, My tracker, My projects). The goal is a useful first answer in under 10 minutes, " +
                    "without a settings page.",
            details =
                listOf(
                    "Your role" to "Product owner",
                    "Stage" to "UI prototype, user testing next",
                    "Beta build" to inDays(19),
                    "Epic" to "CB-214",
                ),
            decisions =
                listOf(
                    SampleDecision(
                        -1,
                        "Maria Lopez",
                        "Keep the reading step under 10 seconds in the demo; the real read can stay in the background.",
                        "Zulip: #browser › onboarding",
                    ),
                    SampleDecision(
                        -3,
                        "You",
                        "Tools that aren’t connected show what they will read, but no access badges.",
                        "Zulip: #browser › permissions",
                    ),
                    SampleDecision(
                        -12,
                        "You and Priya Shah",
                        "Reading starts only after both AI tools are connected.",
                        "Zoom: Design review, Nov 11",
                    ),
                    SampleDecision(
                        -19,
                        "Design review",
                        "Onboarding runs in the chat, not as a step-by-step wizard.",
                        "Zoom: Design review, Nov 4",
                    ),
                    SampleDecision(
                        -24,
                        "Maria Lopez",
                        "Ship onboarding before Glasshouse public beta.",
                        "Outlook: Email “Q4 priorities”",
                    ),
                ),
            actions =
                listOf(
                    due("Send the interview script to Helix Learning", -1, "who" to "You", "ticket" to "CB-236"),
                    due("Finish the clickable prototype for testing", 1, "who" to "You", "ticket" to "CB-231"),
                    due("Review the loader animation with Priya", 2, "who" to "You"),
                    due("Write the release notes for the beta build", 16, "who" to "You", "ticket" to "CB-244"),
                    done("Added Fabric Pass sign-in to Glasshouse", 0, "who" to "You", "ticket" to "CB-240"),
                    done("Showed permissions per tool in Settings", -1, "who" to "You", "ticket" to "CB-238"),
                    done("Agreed the three ready actions with Maria", -6, "who" to "You"),
                    done(
                        "Collected the list of tools for the first question",
                        -10,
                        "who" to "You",
                        "ticket" to "CB-226",
                    ),
                ),
            promises =
                listOf(
                    due(
                        "Send a one-page proposal on personal tools",
                        -2,
                        "from" to "You",
                        "to" to "Maria Lopez",
                        "source" to "Zulip: DM with Maria",
                    ),
                    due(
                        "Share VM start-up times for the demo",
                        1,
                        "from" to "Daniel Kim",
                        "to" to "You",
                        "source" to "Zulip: #glasshouse",
                    ),
                    due(
                        "Invite Omar to the first test session",
                        6,
                        "from" to "You",
                        "to" to "Omar Haddad",
                        "source" to "Outlook: Email “Helix interviews”",
                    ),
                    done(
                        "Send the final icons for the tools list",
                        -2,
                        "from" to "Priya Shah",
                        "to" to "You",
                        "source" to "Zulip: #design",
                    ),
                ),
            followUps =
                listOf(
                    due(
                        "Helix Learning hasn’t confirmed the Dec 2 interview slot",
                        0,
                        "with" to "Helix Learning",
                        "source" to "Outlook: Email “Interview slots”",
                    ),
                    due(
                        "Ask Tom whether the beta build can go to QA on Monday",
                        3,
                        "with" to "Tom Becker",
                        "source" to "Zulip: #browser › releases",
                    ),
                    done(
                        "Thank Lena for the task-grouping notes",
                        -4,
                        "with" to "Lena Novak",
                        "source" to "Zulip: DM with Lena",
                    ),
                ),
            metrics =
                listOf(
                    SampleMetric("Time to first answer", "7 min", "Target under 10 min"),
                    SampleMetric("Tools connected in a first run", "3.4", "Average across 12 test runs"),
                    SampleMetric("Runs finished without help", "9 of 12", "Last test round"),
                    SampleMetric("Open tickets in the epic", "6", "4 closed this week"),
                ),
            questions =
                listOf(
                    SampleQuestion("How long can the first read take before users drop off?", "Maria Lopez", -5),
                    SampleQuestion("Do we ask about personal tools in the first run, or later?", "You", -8),
                    SampleQuestion(
                        "Should Glasshouse be one of the ready actions?",
                        "Priya Shah",
                        -15,
                        "No, it stays in the sidebar (decided Nov 11).",
                    ),
                ),
            working =
                listOf(
                    SampleWork("c-priya", "Loader and “Ready!” screen designs", -2),
                    SampleWork("c-daniel", "Reading tools in the background after connect", -4, "CB-233"),
                    SampleWork("c-tom", "Test plan for the beta build", -1, "CB-245"),
                    SampleWork("c-maria", "Sprint scope for the beta", -3),
                ),
            related = listOf("pr-browser", "pr-glasshouse", "t-browser", "a-interviews", "p-permissions"),
            sources = listOf("Claude Code" to 18, "Zulip" to 42, "Outlook" to 9, "YouTrack" to 12),
        ),
        SampleThing(
            "p-glasshouse-beta",
            "project",
            "Glasshouse beta",
            "Paused",
            1.days,
            "VS Code on a virtual machine, opened from the browser with Fabric Pass sign-in.",
            summary =
                "Private beta of Glasshouse for 30 internal developers. Each user gets VS Code on a virtual machine, " +
                    "opened from the Construct sidebar after signing in with Fabric Pass (GitHub SSO).",
            details =
                listOf(
                    "Your role" to "Product manager",
                    "Stage" to "Private beta",
                    "Users" to "30 internal developers",
                    "Public beta" to "Q1",
                ),
            decisions =
                listOf(
                    SampleDecision(
                        -2,
                        "Daniel Kim",
                        "VMs stop after 30 minutes without activity.",
                        "Zulip: #glasshouse",
                    ),
                    SampleDecision(
                        -9,
                        "You",
                        "Second beta group: the data science team.",
                        "Outlook: Email “Beta group 2”",
                    ),
                ),
            actions =
                listOf(
                    due("Send the feedback survey to beta users", 2, "who" to "You", "ticket" to "GH-58"),
                    due("Decide whether full screen is the default", 9, "who" to "You"),
                    done("Invited the second beta group", -4, "who" to "You"),
                ),
            promises =
                listOf(
                    due(
                        "Cut median start-up time below 30 s",
                        12,
                        "from" to "Daniel Kim",
                        "to" to "You",
                        "source" to "Zulip: #glasshouse",
                    ),
                ),
            followUps =
                listOf(
                    due(
                        "Northwind Hosting hasn’t sent the new price list",
                        -3,
                        "with" to "Northwind Hosting",
                        "source" to "Outlook: Email “VM pricing”",
                    ),
                ),
            metrics =
                listOf(
                    SampleMetric("Median VM start-up", "38 s", "Target under 30 s"),
                    SampleMetric("Weekly active beta users", "21 of 30", "+4 since last week"),
                ),
            questions = listOf(SampleQuestion("Should a VM keep running when the tab is closed?", "Daniel Kim", -6)),
            working =
                listOf(
                    SampleWork("c-daniel", "Faster VM start-up", -5, "GH-61"),
                    SampleWork("c-tom", "Testing the Fabric Pass sign-in", -1, "GH-60"),
                ),
            related = listOf("pr-glasshouse", "pr-fabric-pass", "t-platform", "pa-northwind"),
            sources = listOf("Zulip" to 27, "Outlook" to 6, "VS Code" to 4),
        ),
        SampleThing(
            "p-permissions",
            "project",
            "Permissions page redesign",
            "Abandoned",
            3.hours,
            "One page that shows what every connected tool reads and what it can do.",
            summary =
                "Redesign of Settings → Collection so a user can check all critical permissions at one glance: every " +
                    "tool with its icon, what Construct reads there and whether it can act, with or without asking.",
            details = listOf("Your role" to "Owner", "Stage" to "Prototype", "Ticket" to "CB-238"),
            decisions =
                listOf(
                    SampleDecision(
                        0,
                        "You",
                        "No access badges on tools that aren’t connected.",
                        "Zulip: #browser › permissions",
                    ),
                ),
            actions =
                listOf(
                    due("Test “Can act” vs “Read only” with 3 users", 4, "who" to "You", "ticket" to "CB-239"),
                    done("Built the tools list with icons", -1, "who" to "You", "ticket" to "CB-238"),
                ),
            questions =
                listOf(
                    SampleQuestion("Should drafts written without asking need a separate switch?", "Maria Lopez", -1),
                ),
            working = listOf(SampleWork("c-priya", "Final icons for all tools", -2)),
            related = listOf("p-onboarding", "pr-browser"),
            sources = listOf("Claude Code" to 5, "Zulip" to 8),
        ),
        SampleThing(
            "p-youtrack-sync",
            "project",
            "My tracker → YouTrack",
            "Active",
            3.days,
            "Submit tracked time to YouTrack tickets in one click.",
            summary =
                "The My tracker groups the user’s work by task and lets them log the time on YouTrack tickets after " +
                    "a review.",
            details = listOf("Your role" to "Product manager", "Stage" to "In development", "Epic" to "CB-198"),
            actions =
                listOf(
                    due("Decide what happens to tasks without a ticket", -4, "who" to "You", "ticket" to "CB-203"),
                    done("Wrote the review step before submitting", -3, "who" to "You", "ticket" to "CB-202"),
                    due("Review the submit flow with Helix Learning", 8, "who" to "You"),
                ),
            promises =
                listOf(
                    due(
                        "Share accuracy numbers for task grouping",
                        1,
                        "from" to "Lena Novak",
                        "to" to "You",
                        "source" to "Zulip: DM with Lena",
                    ),
                ),
            metrics = listOf(SampleMetric("Tasks matched to a ticket", "72%", "Goal 85%")),
            working =
                listOf(
                    SampleWork("c-daniel", "YouTrack API: logging work items", -6, "CB-201"),
                    SampleWork("c-lena", "Grouping sessions into tasks", -10, "CB-199"),
                ),
            related = listOf("pr-agent", "pa-youtrack", "cu-helix"),
            sources = listOf("YouTrack" to 7, "Zulip" to 11),
        ),
        SampleThing(
            "p-q1-roadmap",
            "project",
            "Q1 roadmap",
            "Paused",
            8.days,
            "What the browser team commits to for January–March.",
            summary =
                "Quarterly roadmap for Construct. Three candidate themes: onboarding, Glasshouse public beta " +
                    "and mobile scenarios.",
            details = listOf("Your role" to "Author", "Management review" to inDays(22)),
            actions =
                listOf(
                    due("Draft the roadmap deck", 10, "who" to "You"),
                    done("Listed the three candidate themes", -7, "who" to "You"),
                ),
            questions = listOf(SampleQuestion("Is mobile in Q1 or Q2?", "Omar Haddad", -7)),
            related = listOf("p-onboarding", "p-glasshouse-beta", "p-mobile", "a-roadmap"),
            sources = listOf("Outlook" to 4, "MS PowerPoint" to 2),
        ),
        SampleThing(
            "p-mobile",
            "project",
            "Mobile scenarios",
            "Abandoned",
            14.days,
            "Which parts of Construct people need on the phone.",
            summary =
                "Early research into mobile use: reading the plan, answering in chat and approving actions on the go.",
            actions =
                listOf(
                    due("Summarise the 3 mobile interviews", 5, "who" to "You"),
                    done("Ran the third mobile interview", -14, "who" to "You"),
                ),
            related = listOf("p-q1-roadmap", "a-interviews"),
            sources = listOf("Zoom" to 3),
        ),
        SampleThing(
            "pr-browser",
            "product",
            "Construct",
            "In development",
            3.hours,
            "Desktop browser with a personal agent that learns from your work tools.",
            summary =
                "The desktop app you work on. It reads the user’s tools (with permission), keeps a memory of their " +
                    "work and helps plan, track time and find context.",
            details =
                listOf("Your role" to "Product manager", "Version" to "1.0.0", "Platform" to "macOS, Windows next"),
            related = listOf("p-onboarding", "p-permissions", "pr-glasshouse", "pr-agent", "co-recallio"),
            sources = listOf("Claude Code" to 64, "Zulip" to 180),
        ),
        SampleThing(
            "pr-glasshouse",
            "product",
            "Glasshouse",
            "Beta",
            1.days,
            "VS Code on a virtual machine inside the browser.",
            summary = "Remote development environment opened from Construct. Uses Fabric Pass for sign-in.",
            details = listOf("Stage" to "Private beta", "Sign-in" to "Fabric Pass"),
            related = listOf("p-glasshouse-beta", "pr-fabric-pass", "pr-browser"),
            sources = listOf("Zulip" to 31),
        ),
        SampleThing(
            "pr-fabric-pass",
            "product",
            "Fabric Pass",
            "Live",
            5.days,
            "Single sign-on with GitHub for Constructor Fabric apps.",
            summary =
                "The company’s sign-in service. Users sign in once with GitHub and get access to Glasshouse and " +
                    "other apps.",
            details = listOf("Owner" to "Platform team", "Used by" to "3 products"),
            related = listOf("pr-glasshouse", "t-platform"),
            sources = listOf("Outlook" to 3),
        ),
        SampleThing(
            "pr-agent",
            "product",
            "Construct Agent",
            "In development",
            2.days,
            "The local agent that reads tools and answers questions.",
            summary =
                "Runs on the user’s computer, collects sessions from connected tools and stores facts in memory. " +
                    "Uses the model set in Settings.",
            details = listOf("Owner" to "Daniel Kim", "Model" to "Set in Settings"),
            related = listOf("pr-browser", "p-youtrack-sync", "pa-openmodel"),
            sources = listOf("Claude Code" to 22),
        ),
        SampleThing(
            "a-planning",
            "activity",
            "Sprint planning",
            "Weekly",
            1.days,
            "Weekly planning with the browser team.",
            summary = "Every Monday at 10:00 with the browser team. You bring priorities; Maria brings capacity.",
            details = listOf("When" to "Mondays, 10:00", "With" to "Maria, Daniel, Priya, Tom"),
            related = listOf("t-browser"),
            sources = listOf("Outlook" to 12, "Zoom" to 8),
        ),
        SampleThing(
            "a-interviews",
            "activity",
            "User interviews",
            "2–3 a week",
            2.days,
            "Talks with customers about how they use Construct.",
            summary = "You run 2–3 interviews a week and turn findings into scenarios and requirements.",
            details = listOf("This month" to "9 interviews", "Customers" to "Helix Learning, Northbridge University"),
            related = listOf("cu-helix", "cu-northbridge", "p-onboarding", "p-mobile"),
            sources = listOf("Zoom" to 14, "Outlook" to 20),
        ),
        SampleThing(
            "a-design-review",
            "activity",
            "Design reviews",
            "Weekly",
            4.days,
            "Reviewing new screens with design and engineering.",
            details = listOf("When" to "Thursdays, 15:00", "With" to "Priya, Maria"),
            related = listOf("t-design"),
            sources = listOf("Zoom" to 6),
        ),
        SampleThing(
            "a-roadmap",
            "activity",
            "Roadmap reviews",
            "Quarterly",
            9.days,
            "Presenting the roadmap to management.",
            details = listOf("Next" to "Q1 roadmap"),
            related = listOf("p-q1-roadmap"),
            sources = listOf("MS PowerPoint" to 3),
        ),
        SampleThing(
            "a-one-on-ones",
            "activity",
            "1:1s",
            "Every 2 weeks",
            6.days,
            "Regular one-to-ones with your closest colleagues.",
            details = listOf("With" to "Maria, Priya, Daniel, Omar"),
            sources = listOf("Outlook" to 16),
        ),
        SampleThing(
            "t-browser",
            "team",
            "Browser team",
            "6 people",
            2.days,
            "Builds Construct.",
            summary = "The team you work in. Led by Maria Lopez.",
            details = listOf("Lead" to "Maria Lopez", "Members" to "Daniel, Priya, Tom, Lena, you"),
            related = listOf("pr-browser", "a-planning"),
            sources = listOf("Zulip" to 240),
        ),
        SampleThing(
            "t-platform",
            "team",
            "Platform team",
            "8 people",
            5.days,
            "Runs Fabric Pass and the virtual machines behind Glasshouse.",
            details = listOf("Owns" to "Fabric Pass, Glasshouse VMs"),
            related = listOf("pr-fabric-pass", "pr-glasshouse"),
            sources = listOf("Zulip" to 38),
        ),
        SampleThing(
            "t-design",
            "team",
            "Design",
            "4 people",
            3.days,
            "Product design for all Construct apps.",
            details = listOf("Your contact" to "Priya Shah"),
            related = listOf("a-design-review"),
            sources = listOf("Zulip" to 51),
        ),
        SampleThing(
            "t-sales",
            "team",
            "Sales",
            "5 people",
            10.days,
            "Sells Construct to universities and training companies.",
            details = listOf("Your contact" to "Omar Haddad"),
            related = listOf("cu-helix", "cu-northbridge"),
            sources = listOf("Outlook" to 17),
        ),
        SampleThing(
            "co-recallio",
            "competitor",
            "Recallio",
            "Direct",
            2.days,
            "Desktop app that records everything on screen and makes it searchable.",
            summary =
                "Mentioned in interviews as “creepy but useful”. Customers worry about recording everything; this is " +
                    "why Construct shows permissions per tool.",
            details = listOf("Price" to "\$20 a month", "Mentioned by" to "4 interviewees"),
            related = listOf("pr-browser", "p-permissions"),
            sources = listOf("Zoom" to 4, "Chrome" to 9),
        ),
        SampleThing(
            "co-contextly",
            "competitor",
            "Contextly",
            "Indirect",
            6.days,
            "Meeting notes tool that builds context from calendar and email.",
            details = listOf("Overlap" to "Meeting briefs, follow-ups"),
            related = listOf("a-interviews"),
            sources = listOf("Chrome" to 6),
        ),
        SampleThing(
            "co-mindtrail",
            "competitor",
            "MindTrail",
            "Indirect",
            20.days,
            "Personal knowledge base with an AI assistant.",
            details = listOf("Overlap" to "Personal memory"),
            sources = listOf("Chrome" to 3),
        ),
        SampleThing(
            "c-maria",
            "person",
            "Maria Lopez",
            "Engineering lead",
            3.hours,
            "Leads the browser team; you plan sprints together.",
            summary =
                "Maria leads the browser team. You agree scope and priorities with her every Monday. She prefers " +
                    "short written proposals before meetings.",
            details =
                listOf(
                    "Team" to "Browser team",
                    "Now working on" to "Sprint scope for the beta",
                    "Usual channel" to "Zulip",
                ),
            related = listOf("t-browser", "p-onboarding", "p-q1-roadmap", "a-planning"),
            sources = listOf("Zulip" to 96, "Outlook" to 14),
        ),
        SampleThing(
            "c-daniel",
            "person",
            "Daniel Kim",
            "Backend engineer",
            1.days,
            "Builds the agent and Glasshouse VMs.",
            summary =
                "Daniel works on Construct Agent and the infrastructure behind Glasshouse. Your go-to person for " +
                    "“is this possible?” questions.",
            details = listOf("Team" to "Browser team", "Now working on" to "Faster VM start-up (GH-61)"),
            related = listOf("pr-agent", "p-glasshouse-beta", "p-youtrack-sync"),
            sources = listOf("Zulip" to 71),
        ),
        SampleThing(
            "c-priya",
            "person",
            "Priya Shah",
            "Product designer",
            2.days,
            "Designs the onboarding and settings screens.",
            details = listOf("Team" to "Design", "Now working on" to "Loader and “Ready!” screen"),
            related = listOf("p-onboarding", "p-permissions", "t-design", "a-design-review"),
            sources = listOf("Zulip" to 54, "Zoom" to 6),
        ),
        SampleThing(
            "c-tom",
            "person",
            "Tom Becker",
            "QA engineer",
            8.days,
            "Tests releases and the Glasshouse beta.",
            details = listOf("Team" to "Browser team", "Now working on" to "Test plan for the beta (CB-245)"),
            related = listOf("p-glasshouse-beta", "t-browser"),
            sources = listOf("YouTrack" to 19),
        ),
        SampleThing(
            "c-lena",
            "person",
            "Lena Novak",
            "Data scientist",
            9.days,
            "Works on how the agent groups work into tasks.",
            details = listOf("Team" to "Browser team", "Now working on" to "Grouping sessions into tasks (CB-199)"),
            related = listOf("pr-agent", "p-youtrack-sync"),
            sources = listOf("Zulip" to 22),
        ),
        SampleThing(
            "c-omar",
            "person",
            "Omar Haddad",
            "Account manager",
            3.days,
            "Brings customer requests from sales.",
            details = listOf("Team" to "Sales", "Accounts" to "Helix Learning, Northbridge University"),
            related = listOf("t-sales", "cu-helix", "cu-northbridge"),
            sources = listOf("Outlook" to 23),
        ),
        SampleThing(
            "cu-helix",
            "customer",
            "Helix Learning",
            "Pilot",
            4.hours,
            "Training company piloting Construct.",
            summary =
                "Pilot customer since September. They want time tracking that fills in timesheets automatically.",
            details = listOf("Seats" to "40", "Pilot ends" to inDays(69), "Contact" to "Through Omar Haddad"),
            related = listOf("a-interviews", "p-youtrack-sync"),
            sources = listOf("Outlook" to 18, "Zoom" to 5),
        ),
        SampleThing(
            "cu-northbridge",
            "customer",
            "Northbridge University",
            "Prospect",
            12.days,
            "University interested in Glasshouse for students.",
            details = listOf("Interest" to "Glasshouse for 600 students", "Contact" to "Through Omar Haddad"),
            related = listOf("pr-glasshouse", "a-interviews"),
            sources = listOf("Outlook" to 7),
        ),
        SampleThing(
            "pa-northwind",
            "partner",
            "Northwind Hosting",
            "Infrastructure",
            9.days,
            "Hosts the virtual machines for Glasshouse.",
            details = listOf("Contract" to "Until 2027", "Waiting for" to "New price list"),
            related = listOf("p-glasshouse-beta", "t-platform"),
            sources = listOf("Outlook" to 5),
        ),
        SampleThing(
            "pa-openmodel",
            "partner",
            "OpenModel Labs",
            "Model provider",
            15.days,
            "Provides the language model the agent uses.",
            details = listOf("Type" to "API partner"),
            related = listOf("pr-agent"),
            sources = listOf("Outlook" to 3),
        ),
        SampleThing(
            "pa-youtrack",
            "partner",
            "YouTrack",
            "Integration",
            3.days,
            "Issue tracker the My tracker logs time to.",
            details = listOf("Used for" to "Tickets and time logging"),
            related = listOf("p-youtrack-sync"),
            sources = listOf("YouTrack" to 31),
        ),
    )

private val personalThings: List<SampleThing> =
    listOf(
        SampleThing(
            "pp-sam",
            "person",
            "Sam",
            "Partner",
            5.hours,
            "Plans the apartment renovation with you.",
            details = listOf("Talks about" to "Renovation, weekend plans"),
            related = listOf("ppj-renovation"),
            sources = listOf("Telegram" to 120),
            space = "personal",
        ),
        SampleThing(
            "pp-mia",
            "person",
            "Mia",
            "Sister",
            2.days,
            "Runs with you on weekends.",
            details = listOf("Talks about" to "Running, family"),
            related = listOf("pa-running"),
            sources = listOf("WhatsApp" to 45),
            space = "personal",
        ),
        SampleThing(
            "pp-ivan",
            "person",
            "Ivan",
            "Running coach",
            9.days,
            "Sends your weekly training plan.",
            details = listOf("Sends" to "Training plan every Sunday"),
            related = listOf("ppj-marathon", "pa-running"),
            sources = listOf("Telegram" to 18),
            space = "personal",
        ),
        SampleThing(
            "ppj-renovation",
            "project",
            "Apartment renovation",
            "Active",
            6.hours,
            "Kitchen first, then the bathroom.",
            summary = "You and Sam are renovating the kitchen. Builders start in January.",
            actions =
                listOf(
                    due("Choose the countertop", 1, "who" to "You and Sam"),
                    due("Book the electrician", -2, "who" to "You"),
                    done("Signed the contract with the builders", -5, "who" to "You"),
                ),
            promises =
                listOf(
                    due(
                        "Send three kitchen layouts",
                        3,
                        "from" to "Sam",
                        "to" to "You",
                        "source" to "Telegram: Chat with Sam",
                    ),
                ),
            related = listOf("pp-sam"),
            sources = listOf("Telegram" to 64, "Chrome" to 22),
            space = "personal",
        ),
        SampleThing(
            "ppj-marathon",
            "project",
            "Half-marathon training",
            "Active",
            4.days,
            "Training for the spring half-marathon.",
            summary = "Ivan sends a plan every Sunday; Mia joins the Saturday long runs.",
            actions =
                listOf(
                    due("Register for the race", 6, "who" to "You"),
                    done("Bought new running shoes", -9, "who" to "You"),
                ),
            metrics = listOf(SampleMetric("Longest run", "14 km", "Goal 21 km by March")),
            related = listOf("pp-ivan", "pp-mia", "pa-running"),
            sources = listOf("Telegram" to 18),
            space = "personal",
        ),
        SampleThing(
            "ppj-spanish",
            "project",
            "Spanish course",
            "Paused",
            30.days,
            "B1 course, paused until January.",
            actions =
                listOf(
                    due("Pay for the January module", 20, "who" to "You"),
                    done("Finished unit 6 of the B1 course", -30, "who" to "You"),
                ),
            related = listOf("pa-spanish"),
            sources = listOf("Outlook" to 4),
            space = "personal",
        ),
        SampleThing(
            "pa-running",
            "activity",
            "Running",
            "3 times a week",
            1.days,
            "Tuesday and Thursday runs, long run on Saturday.",
            details = listOf("With" to "Mia on Saturdays"),
            related = listOf("pp-mia", "pp-ivan", "ppj-marathon"),
            sources = listOf("WhatsApp" to 30),
            space = "personal",
        ),
        SampleThing(
            "pa-spanish",
            "activity",
            "Spanish lessons",
            "Paused",
            30.days,
            "Online lessons on Wednesday evenings.",
            details = listOf("When" to "Wednesdays, 19:00"),
            related = listOf("ppj-spanish"),
            sources = listOf("Outlook" to 6),
            space = "personal",
        ),
        SampleThing(
            "pa-reading",
            "activity",
            "Book club",
            "Monthly",
            11.days,
            "Monthly book club with friends.",
            details = listOf("Reading now" to "Chosen by the group on WhatsApp"),
            sources = listOf("WhatsApp" to 26),
            space = "personal",
        ),
    )
