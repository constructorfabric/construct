package cf.construct.mobile.core.sync

import cf.construct.mobile.core.model.SessionSpan
import cf.construct.mobile.core.model.TrackerSpan
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class SyncSessionsTest {
    private fun read(text: String) = trackerSessions(Json.parseToJsonElement(text).jsonObject)

    @Test
    fun theSessionsOfAPeriodAreReadWithTheirGroups() {
        val read =
            read(
                """{"kind":"tracker-sessions","period":"week","start":"2026-11-30","base":100,
                "sessions":[["claude-code","aaaa1111","Atlas","ATL-1"],["codex","bbbb2222","Atlas","No ticket"]],
                "groups":{"project":[["Atlas",[[0,1,59,60],[1,60,89,30]]]]}}""",
            )
        assertEquals(TrackerSpan.WEEK to "2026-11-30", read?.first)
        assertEquals(listOf("aaaa1111", "bbbb2222"), read?.second?.sessions?.map { it.id })
        assertEquals(
            listOf(SessionSpan(0, 1, 59, 60), SessionSpan(1, 60, 89, 30)),
            read
                ?.second
                ?.groups
                ?.get("project")
                ?.single()
                ?.spans,
        )
    }

    @Test
    fun aSpanOfASessionThatIsNotListedIsLeftOutAndAnotherKindIsNoSessions() {
        val read =
            read(
                """{"kind":"tracker-sessions","period":"day","start":"2026-11-30","base":100,
                "sessions":[["claude-code","aaaa1111","Atlas","ATL-1"]],
                "groups":{"ticket":[["ATL-1",[[0,1,2,2],[5,1,2,2]]]]}}""",
            )
        assertEquals(
            1,
            read
                ?.second
                ?.groups
                ?.get("ticket")
                ?.single()
                ?.spans
                ?.size,
        )
        assertNull(read("""{"kind":"tracker","period":"day","start":"2026-11-30"}"""))
    }
}
