package cf.construct.mobile.core.construct

import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.MemoryLink
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.time.Duration
import kotlin.time.Duration.Companion.days
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Instant

/**
 * An example profile as full as the one the design shows: eight kinds of things for work and three for personal
 * life, each with the status, the profile lines, the last finished step and the people the Memory page draws. It is
 * for the screenshot tours of the debug builds, behind [FakeConstruct.useExampleProfile]; no release build reaches it.
 */
internal object MemorySample {
    /** The version the example profile reports. */
    const val VERSION = 7L

    /** The example profile as it stands at [now]: every thing was learned the [Sample.age] before it. */
    fun profile(now: Instant): MemoryFacts {
        val things = work + personal
        val facts =
            things.flatMap { sample ->
                val stored = now - sample.age
                listOfNotNull(sample.fact(stored), sample.lastWorked?.let { sample.step(it, stored - 1.minutes) })
            } + MemorySamplePages.facts(now)
        val links =
            things.flatMap { sample ->
                sample.people.map { MemoryLink(it, "works_on", sample.id, JsonObject(emptyMap())) }
            } + MemorySamplePages.links
        return MemoryFacts(facts, VERSION, links, MemorySamplePages.learned)
    }

    private class Sample(
        val id: String,
        val kind: String,
        val name: String,
        val status: String,
        val age: Duration,
        val details: List<Pair<String, String>> = emptyList(),
        val lastWorked: String? = null,
        val people: List<String> = emptyList(),
        val space: String = "work",
    ) {
        fun fact(stored: Instant): MemoryFact =
            MemoryFact(
                id,
                kind,
                kind,
                buildJsonObject {
                    put("name", name)
                    // A person has no status: what they do is the line under their name.
                    put(if (kind == "person") "profession" else "status", status)
                    details.forEach { (label, value) -> put(label.lowercase().replace(' ', '_'), value) }
                },
                stored.toString(),
                space = space,
            )

        /** The newest finished action of the thing: the line "Last worked on" shows. */
        fun step(
            text: String,
            stored: Instant,
        ): MemoryFact =
            MemoryFact(
                "$id-step",
                "commitment",
                "commitment",
                buildJsonObject {
                    put("text", text)
                    put("done", true)
                    put("kind", "action")
                },
                stored.toString(),
                space = space,
                owner = id,
            )
    }

    private fun project(
        id: String,
        name: String,
        status: String,
        age: Duration,
        lastWorked: String,
        details: List<Pair<String, String>> = emptyList(),
        people: List<String> = emptyList(),
        space: String = "work",
    ) = Sample(id, "project", name, status, age, details, lastWorked, people, space)

    /** A thing of the kind this string names; [space] picks personal life instead of work. */
    private fun String.thing(
        id: String,
        name: String,
        status: String,
        age: Duration,
        vararg details: Pair<String, String>,
        space: String = "work",
    ) = Sample(id, this, name, status, age, details.toList(), space = space)

    private val work =
        listOf(
            project(
                "p-onboarding",
                "Construct Browser onboarding",
                "Active",
                2.hours,
                "Added Fabric Pass sign-in to Glasshouse",
                listOf(
                    "Summary" to
                        "First-run chat that connects tools and builds the user’s plan, tracker and projects.",
                    "Your role" to "Product owner",
                    "Stage" to "UI prototype, user testing next",
                ),
                listOf("c-priya", "c-daniel", "c-tom", "c-maria"),
            ),
            project(
                "p-glasshouse-beta",
                "Glasshouse beta",
                "Paused",
                1.days,
                "Invited the second beta group",
                listOf(
                    "Summary" to "VS Code on a virtual machine, opened from the browser with Fabric Pass sign-in.",
                    "Your role" to "Product manager",
                    "Stage" to "Private beta",
                ),
                listOf("c-daniel", "c-tom"),
            ),
            project(
                "p-permissions",
                "Permissions page redesign",
                "Abandoned",
                3.hours,
                "Built the tools list with icons",
                listOf(
                    "Summary" to "One page that shows what every connected tool reads and what it can do.",
                    "Your role" to "Owner",
                    "Stage" to "Prototype",
                ),
                listOf("c-priya"),
            ),
            project(
                "p-youtrack-sync",
                "My tracker → YouTrack",
                "Active",
                3.days,
                "Wrote the review step before submitting",
                listOf("Your role" to "Product manager", "Stage" to "In development"),
                listOf("c-daniel", "c-lena"),
            ),
            project(
                "p-q1-roadmap",
                "Q1 roadmap",
                "Paused",
                8.days,
                "Listed the three candidate themes",
                listOf(
                    "Summary" to
                        "Quarterly roadmap for Construct Browser. Three candidate themes: onboarding, " +
                        "Glasshouse public beta and mobile scenarios.",
                    "Your role" to "Author",
                    "Management review" to "29 Dec",
                ),
            ),
            project(
                "p-mobile",
                "Mobile scenarios",
                "Abandoned",
                14.days,
                "Ran the third mobile interview",
                listOf("Summary" to "Which parts of Construct people need on the phone."),
            ),
            "product".thing(
                "pr-browser",
                "Construct Browser",
                "In development",
                3.hours,
                "Summary" to "Desktop browser with a personal agent that learns from your work tools.",
                "Your role" to "Product manager",
                "Version" to "1.0.0",
            ),
            "product".thing(
                "pr-glasshouse",
                "Glasshouse",
                "Beta",
                1.days,
                "Stage" to "Private beta",
                "Sign-in" to "Fabric Pass",
            ),
            "product".thing(
                "pr-fabric-pass",
                "Fabric Pass",
                "Live",
                5.days,
                "Owner" to "Platform team",
                "Used by" to "3 products",
            ),
            "product".thing(
                "pr-agent",
                "Construct Agent",
                "In development",
                2.days,
                "Owner" to "Daniel Kim",
                "Model" to "Set in Settings",
            ),
            "activity".thing(
                "a-planning",
                "Sprint planning",
                "Weekly",
                1.days,
                "Summary" to "Weekly planning with the browser team.",
                "When" to "Mondays, 10:00",
                "With" to "Maria, Daniel, Priya, Tom",
            ),
            "activity".thing(
                "a-interviews",
                "User interviews",
                "2–3 a week",
                2.days,
                "This month" to "9 interviews",
                "Customers" to "Helix Learning, Northbridge University",
            ),
            "activity".thing(
                "a-design-review",
                "Design reviews",
                "Weekly",
                4.days,
                "When" to "Thursdays, 15:00",
                "With" to "Priya, Maria",
            ),
            "activity".thing(
                "a-roadmap",
                "Roadmap reviews",
                "Quarterly",
                9.days,
                "Summary" to "Presenting the roadmap to management.",
                "Next" to "Q1 roadmap",
            ),
            "activity".thing("a-one-on-ones", "1:1s", "Every 2 weeks", 6.days, "With" to "Maria, Priya, Daniel, Omar"),
            "team".thing(
                "t-browser",
                "Browser team",
                "6 people",
                2.days,
                "Summary" to "Builds Construct Browser.",
                "Lead" to "Maria Lopez",
                "Members" to "Daniel, Priya, Tom, Lena, you",
            ),
            "team".thing("t-platform", "Platform team", "8 people", 5.days, "Owns" to "Fabric Pass, Glasshouse VMs"),
            "team".thing("t-design", "Design", "4 people", 3.days, "Your contact" to "Priya Shah"),
            "team".thing("t-sales", "Sales", "5 people", 10.days, "Your contact" to "Omar Haddad"),
            "competitor".thing(
                "co-recallio",
                "Recallio",
                "Direct",
                2.days,
                "Summary" to
                    "Mentioned in interviews as “creepy but useful”. Customers worry about recording everything; " +
                    "this is why Construct shows permissions per tool.",
                "Price" to "\$20 a month",
                "Mentioned by" to "4 interviewees",
            ),
            "competitor".thing(
                "co-contextly",
                "Contextly",
                "Indirect",
                6.days,
                "Overlap" to "Meeting briefs, follow-ups",
            ),
            "competitor".thing("co-mindtrail", "MindTrail", "Indirect", 20.days, "Overlap" to "Personal memory"),
            "person".thing(
                "c-maria",
                "Maria Lopez",
                "Engineering lead",
                3.hours,
                "Summary" to
                    "Maria leads the browser team. You agree scope and priorities with her every Monday. " +
                    "She prefers short written proposals before meetings.",
                "Team" to "Browser team",
                "Now working on" to "Sprint scope for the beta",
                "Usual channel" to "Zulip",
            ),
            "person".thing(
                "c-daniel",
                "Daniel Kim",
                "Backend engineer",
                1.days,
                "Team" to "Browser team",
                "Now working on" to "Faster VM start-up (GH-61)",
            ),
            "person".thing(
                "c-priya",
                "Priya Shah",
                "Product designer",
                2.days,
                "Team" to "Design",
                "Now working on" to "Loader and “Ready!” screen",
            ),
            "person".thing(
                "c-tom",
                "Tom Becker",
                "QA engineer",
                8.days,
                "Team" to "Browser team",
                "Now working on" to "Test plan for the beta (CB-245)",
            ),
            "person".thing(
                "c-lena",
                "Lena Novak",
                "Data scientist",
                9.days,
                "Team" to "Browser team",
                "Now working on" to "Grouping sessions into tasks (CB-199)",
            ),
            "person".thing(
                "c-omar",
                "Omar Haddad",
                "Account manager",
                3.days,
                "Team" to "Sales",
                "Accounts" to "Helix Learning, Northbridge University",
            ),
            "customer".thing(
                "cu-helix",
                "Helix Learning",
                "Pilot",
                4.hours,
                "Seats" to "40",
                "Pilot ends" to "14 Feb",
            ),
            "customer".thing(
                "cu-northbridge",
                "Northbridge University",
                "Prospect",
                12.days,
                "Interest" to "Glasshouse for 600 students",
                "Contact" to "Through Omar Haddad",
            ),
            "partner".thing(
                "pa-northwind",
                "Northwind Hosting",
                "Infrastructure",
                9.days,
                "Contract" to "Until 2027",
                "Waiting for" to "New price list",
            ),
            "partner".thing("pa-openmodel", "OpenModel Labs", "Model provider", 15.days, "Type" to "API partner"),
            "partner".thing(
                "pa-youtrack",
                "YouTrack",
                "Integration",
                3.days,
                "Used for" to "Tickets and submitting spent time",
            ),
        )

    private val personal =
        listOf(
            "person".thing(
                "pp-sam",
                "Sam",
                "Partner",
                5.hours,
                "Talks about" to "Renovation, weekend plans",
                space = "personal",
            ),
            "person".thing("pp-mia", "Mia", "Sister", 2.days, "Talks about" to "Running, family", space = "personal"),
            "person".thing(
                "pp-ivan",
                "Ivan",
                "Running coach",
                9.days,
                "Sends" to "Training plan every Sunday",
                space = "personal",
            ),
            project(
                "ppj-renovation",
                "Apartment renovation",
                "Active",
                6.hours,
                "Signed the contract with the builders",
                space = "personal",
            ),
            project(
                "ppj-marathon",
                "Half-marathon training",
                "Active",
                4.days,
                "Bought new running shoes",
                space = "personal",
            ),
            project(
                "ppj-spanish",
                "Spanish course",
                "Paused",
                30.days,
                "Finished unit 6 of the B1 course",
                space = "personal",
            ),
            "activity".thing(
                "pa-running",
                "Running",
                "3 times a week",
                1.days,
                "With" to "Mia on Saturdays",
                space = "personal",
            ),
            "activity".thing(
                "pa-spanish",
                "Spanish lessons",
                "Paused",
                30.days,
                "When" to "Wednesdays, 19:00",
                space = "personal",
            ),
            "activity".thing(
                "pa-reading",
                "Book club",
                "Monthly",
                11.days,
                "Reading now" to "Chosen by the group on WhatsApp",
                space = "personal",
            ),
        )
}
