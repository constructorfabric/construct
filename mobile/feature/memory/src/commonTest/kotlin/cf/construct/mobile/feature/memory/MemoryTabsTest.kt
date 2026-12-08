package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.database.SyncRecord
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.MemoryLink
import cf.construct.mobile.core.model.Outcome
import cf.construct.mobile.core.model.TimeTrackerPeriod
import cf.construct.mobile.core.model.TrackerSpan
import cf.construct.mobile.core.model.TrackerTask
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.datetime.TimeZone
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Instant

@OptIn(ExperimentalCoroutinesApi::class)
class MemoryTabsTest : MemoryTestBase() {
    @Test
    fun theWorkProjectsAndActivitiesAreTheOnesTheTimeTrackerCountedThisWeekUnderItsNames() =
        runTest {
            val pushed =
                PushedMemory(
                    this,
                    listOf(
                        thing("p1", "project", "atlas", status = "Active"),
                        thing("p2", "project", "Old idea"),
                        thing("a1", "activity", "Planning"),
                        thing("h1", "project", "Garden", space = "personal"),
                    ),
                )
            pushed.weeks["2026-01-05"] =
                TimeTrackerPeriod(
                    TrackerSpan.WEEK,
                    "2026-01-05",
                    90,
                    3,
                    emptyList(),
                    listOf(
                        TrackerTask("Plan", "", "Planning", "", "Atlas", 60, 1),
                        TrackerTask("Size", "", "Market analysis", "", "Bravo", 20, 1),
                        TrackerTask("Other tasks", "", "Other", "", "Bravo", 10, 1),
                    ),
                )
            val holder = holderOf(pushed)
            runCurrent()

            val state = holder.state.value
            assertEquals(listOf(MemoryTab("project", 2), MemoryTab("activity", 2)), state.tabs)
            // The profile's "atlas" takes the tracker's name and status; "Old idea" was not worked on.
            assertEquals(
                listOf("Atlas" to "Active", "Bravo" to ""),
                state.sections
                    .first()
                    .rows
                    .map { it.name to it.status },
            )
            holder.chooseKind("activity")
            assertEquals(
                listOf("Market analysis", "Planning"),
                holder.state.value.rows
                    .map { it.name },
            )
            // A thing the profile lacks opens a page made of what the Time tracker counted.
            holder.openThing("time-tracker:activity:Market analysis")
            assertEquals(
                "Market analysis",
                holder.state.value.page
                    ?.name,
            )
            holder.back()
            holder.chooseSpace(MemorySpace.PERSONAL)
            assertEquals(
                listOf("Garden"),
                holder.state.value.rows
                    .map { it.name },
            )
        }

    @Test
    fun workOpensOnEveryKindInOneListWithTheCountsOfEachTab() =
        runTest {
            val (holder, _) = holder()

            val state = holder.state.value
            assertFalse(state.loading)
            assertEquals(MemorySpace.WORK, state.space)
            assertEquals(listOf(MemoryTab("project", 3), MemoryTab("person", 1)), state.tabs)
            assertNull(state.kind)
            assertEquals(4, state.total)
            // One section for each kind in the order of the tabs, each by name.
            assertEquals(
                listOf(
                    "project" to listOf("Construct Browser onboarding", "Glasshouse beta", "Q1 roadmap"),
                    "person" to listOf("Priya Shah"),
                ),
                state.sections.map { section -> section.kind to section.rows.map { it.name } },
            )
            assertEquals(
                listOf("Construct Browser onboarding", "Glasshouse beta", "Q1 roadmap", "Priya Shah"),
                state.rows.map { it.name },
            )
        }

    @Test
    fun personalHasItsOwnTabsInTheOrderOfTheComputersPage() =
        runTest {
            val (holder, _) = holder()

            holder.chooseSpace(MemorySpace.PERSONAL)

            val state = holder.state.value
            assertEquals(listOf(MemoryTab("person", 2), MemoryTab("project", 1)), state.tabs)
            assertNull(state.kind)
            assertEquals(3, state.total)
            assertEquals(
                listOf("person" to listOf("Mia", "Sam"), "project" to listOf("Marathon")),
                state.sections.map { section -> section.kind to section.rows.map { it.name } },
            )
        }

    @Test
    fun aThingWithNoSpaceCountsAsWork() =
        runTest {
            val (holder, _) = holder(listOf(thing("x", "product", "Browser", space = null)))

            assertEquals(listOf(MemoryTab("product", 1)), holder.state.value.tabs)
            holder.chooseSpace(MemorySpace.PERSONAL)
            assertTrue(
                holder.state.value.tabs
                    .isEmpty(),
            )
            assertNull(holder.state.value.kind)
            assertTrue(
                holder.state.value.rows
                    .isEmpty(),
            )
        }

    @Test
    fun aKindWithoutTabsAndAnEntryOfAThingAreNotCounted() =
        runTest {
            val (holder, _) = holder(profile + commitment("k1", "p1", "Send it") + thing("m", "me", "Me"))

            assertEquals(listOf(MemoryTab("project", 3), MemoryTab("person", 1)), holder.state.value.tabs)
        }

    @Test
    fun aKindThePageHasNoNameForIsListedWhenItsThingsAreNamedAndNotOwned() =
        runTest {
            val facts =
                listOf(
                    thing("w1", "workflow", "Release", space = null),
                    thing("w2", "workflow", "Review", space = null),
                    fields("l1", "coding_standard", "label" to "Small commits"),
                    fields("t1", "autonomy_policy", "text" to "Ask before deleting"),
                    fields("n1", "ticket", "status" to "Open"),
                    fields("o1", "workflow", "name" to "Owned step", owner = "w1"),
                    thing("m", "me", "Me"),
                    thing("p1", "project", "Glasshouse beta"),
                )
            val (holder, _) = holder(facts)

            assertEquals(
                listOf(
                    MemoryTab("project", 1),
                    MemoryTab("autonomy_policy", 1),
                    MemoryTab("coding_standard", 1),
                    MemoryTab("workflow", 2),
                ),
                holder.state.value.tabs,
            )
            holder.chooseKind("workflow")
            assertEquals(
                listOf("Release", "Review"),
                holder.state.value.rows
                    .map { it.name },
            )
            holder.chooseKind("coding_standard")
            assertEquals(
                listOf("Small commits"),
                holder.state.value.rows
                    .map { it.name },
            )
            holder.chooseKind("autonomy_policy")
            assertEquals(
                listOf("Ask before deleting"),
                holder.state.value.rows
                    .map { it.name },
            )
            holder.chooseSpace(MemorySpace.PERSONAL)
            assertTrue(
                holder.state.value.tabs
                    .isEmpty(),
            )
        }

    @Test
    fun theOtherKindsOfAPersonalSpaceFollowTheNamedOnesByName() =
        runTest {
            val facts =
                listOf(
                    thing("a", "workflow", "Morning run", space = "personal"),
                    thing("b", "hobby", "Chess", space = "personal"),
                    thing("c", "person", "Sam", space = "personal"),
                    thing("d", "Garden", "Roses", space = "personal"),
                )
            val (holder, _) = holder(facts)
            holder.chooseSpace(MemorySpace.PERSONAL)

            assertEquals(
                listOf(
                    MemoryTab("person", 1),
                    MemoryTab("Garden", 1),
                    MemoryTab("hobby", 1),
                    MemoryTab("workflow", 1),
                ),
                holder.state.value.tabs,
            )
        }

    private fun fields(
        id: String,
        kind: String,
        vararg values: Pair<String, String>,
        owner: String? = null,
    ) = MemoryFact(
        id,
        kind,
        kind,
        buildJsonObject { values.forEach { (key, value) -> put(key, value) } },
        "2026-01-10T07:00:00Z",
        owner = owner,
    )

    @Test
    fun chosenTabListsItsKindAndAnUnknownTabIsIgnored() =
        runTest {
            val (holder, _) = holder()

            holder.chooseKind("person")
            assertEquals("person", holder.state.value.kind)
            assertEquals(
                listOf("Priya Shah"),
                holder.state.value.rows
                    .map { it.name },
            )

            holder.chooseKind("team")
            assertEquals("person", holder.state.value.kind)

            // Null is every kind again.
            holder.chooseKind(null)
            assertNull(holder.state.value.kind)
            assertEquals(4, holder.state.value.rows.size)
        }

    @Test
    fun searchKeepsTheThingsWhoseNameHoldsTheTextInAnyCase() =
        runTest {
            val (holder, _) = holder()

            holder.search("  ONBOARD ")

            assertEquals(
                listOf("Construct Browser onboarding"),
                holder.state.value.rows
                    .map { it.name },
            )
            assertEquals("  ONBOARD ", holder.state.value.search)
            // The counts of the tabs do not follow the search.
            assertEquals(
                3,
                holder.state.value.tabs
                    .first()
                    .count,
            )

            holder.search("zzz")
            assertTrue(
                holder.state.value.rows
                    .isEmpty(),
            )

            holder.search("")
            assertEquals(4, holder.state.value.rows.size)
        }

    @Test
    fun searchAlsoMatchesTheSummaryAndTheStatus() =
        runTest {
            val facts =
                listOf(
                    thing("p1", "project", "Atlas", summary = "The release planner."),
                    thing("p2", "project", "Bravo", status = "Paused"),
                    thing("p3", "project", "Delta"),
                )
            val (holder, _) = holder(facts)

            holder.search("PLANNER")
            assertEquals(
                listOf("Atlas"),
                holder.state.value.rows
                    .map { it.name },
            )
            holder.search("paused")
            assertEquals(
                listOf("Bravo"),
                holder.state.value.rows
                    .map { it.name },
            )
        }

    @Test
    fun searchStaysWhenAnotherKindIsChosenAndIsClearedByAnotherSpace() =
        runTest {
            val (holder, _) = holder()
            holder.search("priya")
            // Every kind is searched, and a section with no match is left out.
            assertEquals(
                listOf("Priya Shah"),
                holder.state.value.rows
                    .map { it.name },
            )
            assertEquals(
                listOf("person"),
                holder.state.value.sections
                    .map { it.kind },
            )

            holder.chooseKind("project")
            assertEquals("priya", holder.state.value.search)
            assertTrue(
                holder.state.value.rows
                    .isEmpty(),
            )
            holder.chooseKind("person")
            assertEquals(1, holder.state.value.rows.size)
            holder.chooseKind(null)
            assertEquals("priya", holder.state.value.search)

            holder.chooseSpace(MemorySpace.PERSONAL)
            assertEquals("", holder.state.value.search)
            assertNull(holder.state.value.kind)
        }

    @Test
    fun anEmptyCopyIsLoadingFirstThenSaysNothingIsLearned() =
        runTest {
            val pushed = PushedMemory(this, emptyList())
            val holder = holderOf(pushed)
            assertTrue(holder.state.value.loading)
            assertFalse(holder.state.value.nothingLearned)

            runCurrent()

            assertFalse(holder.state.value.loading)
            assertTrue(holder.state.value.nothingLearned)
        }

    @Test
    fun aChangeInTheCopyShowsAndATabWhoseLastThingWentGivesWayToEveryKind() =
        runTest {
            val (holder, pushed) = holder()
            holder.chooseKind("person")

            pushed.put(profile.filter { it.factId != "c1" })
            runCurrent()

            val state = holder.state.value
            assertEquals(listOf(MemoryTab("project", 3)), state.tabs)
            assertNull(state.kind)
            assertEquals(3, state.rows.size)
        }

    @Test
    fun theTabAndSearchStayWhenTheCopyChanges() =
        runTest {
            val (holder, pushed) = holder()
            holder.chooseKind("person")

            pushed.put(profile + thing("c2", "person", "Daniel"))
            runCurrent()

            assertEquals("person", holder.state.value.kind)
            assertEquals(
                listOf("Daniel", "Priya Shah"),
                holder.state.value.rows
                    .map { it.name },
            )
        }

    @Test
    fun aFailedFirstReadSaysWhyAndNotThatNothingIsLearned() =
        runTest {
            val pushed = PushedMemory(this, emptyList())
            pushed.facts.value = Outcome.Failed("offline")
            val holder = holderOf(pushed)
            runCurrent()

            val state = holder.state.value
            assertFalse(state.loading)
            assertEquals("offline", state.failure)
            assertFalse(state.nothingLearned)
        }

    @Test
    fun theWorkTabsFollowTheOrderOfTheComputersPage() =
        runTest {
            val kinds = listOf("partner", "customer", "person", "competitor", "team", "activity", "product", "project")
            val (holder, _) = holder(kinds.mapIndexed { i, kind -> thing("k$i", kind, "Name $i") })

            assertEquals(
                listOf("project", "product", "activity", "team", "competitor", "person", "customer", "partner"),
                holder.state.value.tabs
                    .map { it.kind },
            )
        }

    @Test
    fun theFirstGoodReadOpensPersonalWhenWorkHasNothing() =
        runTest {
            val (holder, pushed) = holder(profile.filter { it.space == "personal" })

            assertEquals(MemorySpace.PERSONAL, holder.state.value.space)
            assertNull(holder.state.value.kind)
            assertEquals(
                listOf("person", "project"),
                holder.state.value.sections
                    .map { it.kind },
            )

            // Only the first read chooses: a later change that brings work things stays on Personal.
            pushed.put(profile)
            runCurrent()
            assertEquals(MemorySpace.PERSONAL, holder.state.value.space)
        }

    @Test
    fun aSpaceTheyChoseIsNotReplacedByTheFirstRead() =
        runTest {
            val pushed = PushedMemory(this, emptyList())
            pushed.facts.value = Outcome.Failed("offline")
            val holder = holderOf(pushed)
            runCurrent()
            holder.chooseSpace(MemorySpace.WORK)

            pushed.put(profile.filter { it.space == "personal" })
            runCurrent()

            assertEquals(MemorySpace.WORK, holder.state.value.space)
        }

    @Test
    fun theOldFactsOfAComputerWithoutAProfileAreListedByTheirKinds() =
        runTest {
            val facts =
                listOf(
                    legacy("f1", "identity", "Priya Shah"),
                    legacy("f2", "skill", "Kotlin"),
                    legacy("f3", "skill", "Swift"),
                )
            val (holder, _) = holder(facts)

            val state = holder.state.value
            assertFalse(state.nothingLearned)
            assertEquals(listOf(MemoryTab("identity", 1), MemoryTab("skill", 2)), state.tabs)
            holder.chooseKind("skill")
            assertEquals(
                listOf("Kotlin", "Swift"),
                holder.state.value.rows
                    .map { it.name },
            )
        }

    private fun legacy(
        id: String,
        kind: String,
        text: String,
    ) = MemoryFact(id, kind, kind, kotlinx.serialization.json.JsonPrimitive(text), "2026-01-10T07:00:00Z")
}
