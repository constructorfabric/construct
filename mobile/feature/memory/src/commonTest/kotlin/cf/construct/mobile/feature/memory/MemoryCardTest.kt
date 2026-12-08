package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryLearned
import cf.construct.mobile.core.model.MemoryLink
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.datetime.TimeZone
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Instant

/** What a card of the Memory list says about its thing: the last step finished on it, its profile, its people. */
@OptIn(ExperimentalCoroutinesApi::class)
class MemoryCardTest : MemoryTestBase() {
    @Test
    fun aRowShowsItsStatusAndTheLastChange() =
        runTest {
            val facts =
                listOf(
                    thing("p1", "project", "Onboarding", status = "Active", storedAt = "2026-01-10T06:00:00Z"),
                    commitment("a", "p1", "Later one", due = "2026-02-01"),
                    commitment(
                        "c",
                        "p1",
                        "Done one",
                        due = "2026-01-01",
                        done = true,
                        storedAt = "2026-01-10T07:30:00Z",
                    ),
                )
            val (holder, _) = holder(facts)

            val row =
                holder.state.value.rows
                    .single()
            assertEquals("Active", row.status)
            assertEquals("2026-01-10T07:30:00Z", row.changedAt)
            assertEquals(Ago(AgoUnit.MINUTES, 30), row.changed)
        }

    @Test
    fun theLastWorkedOnLineIsTheNewestDoneActionAndNothingElse() =
        runTest {
            val facts =
                listOf(
                    thing("p1", "project", "A"),
                    commitment("a", "p1", "Old step", done = true, storedAt = "2026-01-05T07:00:00Z"),
                    commitment("b", "p1", "New step", done = true, storedAt = "2026-01-08T07:00:00Z"),
                    commitment("c", "p1", "Open step", storedAt = "2026-01-09T07:00:00Z"),
                    commitment(
                        "d",
                        "p1",
                        "A promise",
                        done = true,
                        storedAt = "2026-01-09T08:00:00Z",
                        kind = "promise",
                    ),
                    commitment(
                        "e",
                        "p1",
                        "A follow-up",
                        done = true,
                        storedAt = "2026-01-09T09:00:00Z",
                        kind = "follow-up",
                    ),
                    thing("p2", "project", "B"),
                    commitment("f", "p2", "Open one"),
                    thing("p3", "project", "C"),
                )
            val (holder, _) = holder(facts)

            assertEquals(
                listOf("New step", null, null),
                holder.state.value.rows
                    .map { it.lastWorked },
            )
        }

    @Test
    fun twoLinesOfTheProfileShowOnlyWhenNothingWasFinishedOnTheThing() =
        runTest {
            fun project(
                id: String,
                name: String,
            ) = MemoryFact(
                id,
                "project",
                "project",
                buildJsonObject {
                    put("name", name)
                    put("status", "Active")
                    put("launch_date", "12 Jan")
                    put("region", "EU")
                    put("owner", "Priya")
                },
                "2026-01-10T07:00:00Z",
                space = "work",
            )
            val facts =
                listOf(
                    project("p1", "Busy"),
                    commitment("a", "p1", "Shipped it", done = true),
                    project("p2", "Idle"),
                )
            val (holder, _) = holder(facts)

            val (worked, idle) = holder.state.value.rows
            assertEquals("Shipped it", worked.lastWorked)
            assertTrue(worked.keyFacts.isEmpty())
            assertNull(idle.lastWorked)
            // The name and the status are not lines of the profile; the first two others are, in the profile's order.
            assertEquals(listOf(PageRow("Launch date", "12 Jan"), PageRow("Region", "EU")), idle.keyFacts)
        }

    @Test
    fun aRowListsThePeopleWhoWorkOnItByNameWithTheCountOfTheRest() =
        runTest {
            val names = listOf("Priya Shah", "Sam", "Dana Lee Cho", "Alex", "Zed", "Mia")
            val people = names.mapIndexed { i, name -> thing("c$i", "person", name) }
            val facts = listOf(thing("p1", "project", "Atlas"), thing("p2", "project", "Bravo")) + people
            val links =
                (
                    names.indices.map { MemoryLink("c$it", "works_on", "p1", JsonObject(emptyMap())) } +
                        // The same person twice, a person who is not there, a thing that is no person,
                        // and another kind of link.
                        MemoryLink("c0", "works_on", "p1", JsonObject(emptyMap())) +
                        MemoryLink("gone", "works_on", "p1", JsonObject(emptyMap())) +
                        MemoryLink("p2", "works_on", "p1", JsonObject(emptyMap())) +
                        MemoryLink("c1", "member_of", "p2", JsonObject(emptyMap()))
                )
            val pushed = PushedMemory(this, facts, links = links)
            val holder = holderOf(pushed)
            runCurrent()

            holder.chooseKind("project")
            val (atlas, bravo) = holder.state.value.rows
            // The first four by name, and two more.
            assertEquals(listOf("Alex", "Dana Lee Cho", "Mia", "Priya Shah"), atlas.people.map { it.name })
            assertEquals(listOf("A", "DL", "M", "PS"), atlas.people.map { it.initials })
            assertEquals(2, atlas.morePeople)
            assertEquals(atlas.people.map { it.name.sumOf { c -> c.code } }, atlas.people.map { it.shade })
            // Only those who work on a thing are its people.
            assertTrue(bravo.people.isEmpty())
            assertEquals(0, bravo.morePeople)
        }

    @Test
    fun aCardListsTheToolsThatTaughtItTheMostFirstAndAtMostThree() =
        runTest {
            val learned =
                listOf(
                    MemoryLearned("p1", "editor", 1),
                    MemoryLearned("p1", "Zulip", 8),
                    MemoryLearned("p1", "Outlook", 3),
                    MemoryLearned("p1", "Zoom", 5),
                    MemoryLearned("p2", "mcp.manage_facts", 2),
                    MemoryLearned("p2", "mcp.unknown_tool", 9),
                )
            val facts =
                listOf(thing("p1", "project", "Atlas"), thing("p2", "project", "Bravo"), thing("p3", "project", "C"))
            val holder = holderOf(PushedMemory(this, facts, learned = learned))
            runCurrent()

            val (atlas, bravo, other) = holder.state.value.rows
            assertEquals(listOf("Zulip", "Zoom", "Outlook"), atlas.tools)
            // A raw tool id is worded when known and left out when not, as on the thing's page.
            assertEquals(listOf("AI tool"), bravo.tools)
            assertTrue(other.tools.isEmpty())
        }

    @Test
    fun theOverdueCountAddsTheOpenPastItemsOfEveryThing() =
        runTest {
            val facts =
                listOf(
                    thing("p1", "project", "Atlas"),
                    thing("p2", "project", "Bravo"),
                    commitment("k1", "p1", "Send it", due = "2026-01-09"),
                    commitment("k2", "p1", "Book it", due = "2026-01-03", done = true),
                    commitment("k3", "p2", "Call back", due = "2026-01-07", kind = "promise"),
                    commitment("k4", "p2", "Plan it", due = "2026-01-11"),
                    commitment("k5", "p2", "Someday"),
                )
            val (holder, _) = holder(facts)

            assertEquals(2, holder.state.value.overdue)
        }

    @Test
    fun aPersonShowsWhatTheyDoInPlaceOfAStatus() =
        runTest {
            val person =
                MemoryFact(
                    "c1",
                    "person",
                    "person",
                    buildJsonObject {
                        put("name", "Ivan")
                        put("profession", "Running coach")
                    },
                    "2026-01-10T07:00:00Z",
                    space = "personal",
                )
            val (holder, _) = holder(listOf(person))

            assertEquals(
                "Running coach",
                holder.state.value.rows
                    .single()
                    .status,
            )
        }

    @Test
    fun theDaysOfTheLastChangeFollowTheTimeZoneOfTheComputer() =
        runTest {
            // 20:00 UTC on 9 Jan is already 10 Jan in the computer's Tokyo, so on 11 Jan it was yesterday there.
            val late = Instant.parse("2026-01-11T08:00:00Z")
            val facts = listOf(thing("p1", "project", "A", storedAt = "2026-01-09T20:00:00Z"))
            val pushed = PushedMemory(this, facts)
            val tokyo = holderOf(pushed, zone = "Asia/Tokyo", at = late)
            val utc = holderOf(pushed, zone = "UTC", at = late)
            runCurrent()

            assertEquals(
                Ago(AgoUnit.YESTERDAY),
                tokyo.state.value.rows
                    .single()
                    .changed,
            )
            assertEquals(
                Ago(AgoUnit.DAYS, 2),
                utc.state.value.rows
                    .single()
                    .changed,
            )
        }

    @Test
    fun aCopyWithNoZoneOrAnUnknownOneUsesTheDaysOfThePhone() =
        runTest {
            val facts = listOf(thing("p1", "project", "A", storedAt = "2026-01-08T09:00:00Z"))
            val unknown = holderOf(PushedMemory(this, facts), zone = "Not/AZone")
            val none = holderOf(PushedMemory(this, facts), zone = null)
            runCurrent()

            // Both fall back to the phone's zone, so they cut the day the same way.
            assertEquals(
                none.state.value.rows
                    .single()
                    .changed,
                unknown.state.value.rows
                    .single()
                    .changed,
            )
        }

    @Test
    fun agoFollowsTheSteps() {
        fun at(time: String) = ago(Instant.parse(time), now, TimeZone.UTC)
        assertEquals(Ago(AgoUnit.NOW), at("2026-01-10T07:59:40Z"))
        assertEquals(Ago(AgoUnit.MINUTES, 5), at("2026-01-10T07:55:00Z"))
        assertEquals(Ago(AgoUnit.HOURS, 2), at("2026-01-10T05:30:00Z"))
        assertEquals(Ago(AgoUnit.YESTERDAY), at("2026-01-09T05:00:00Z"))
        assertEquals(Ago(AgoUnit.DAYS, 3), at("2026-01-07T09:00:00Z"))
        assertEquals(Ago(AgoUnit.LAST_WEEK), at("2026-01-01T09:00:00Z"))
        assertEquals(Ago(AgoUnit.WEEKS, 3), at("2025-12-19T09:00:00Z"))
        assertEquals(Ago(AgoUnit.DATE, date = "2025-09-01"), at("2025-09-01T09:00:00Z"))
    }
}
