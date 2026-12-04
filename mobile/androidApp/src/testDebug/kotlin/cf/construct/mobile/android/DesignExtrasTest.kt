package cf.construct.mobile.android

import kotlin.test.Test
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

class DesignExtrasTest {
    @Test
    fun aDebugBuildFillsThePlanTheTicketDetailsAndTheCollectionWithSampleData() {
        val tracker = assertNotNull(trackerExtras())
        assertNotNull(tracker.plan)
        assertNotNull(tracker.unread)
        assertTrue("ATL-1" in tracker.tickets)
        assertTrue(assertNotNull(settingsExtras()).groups.isNotEmpty())
    }
}
