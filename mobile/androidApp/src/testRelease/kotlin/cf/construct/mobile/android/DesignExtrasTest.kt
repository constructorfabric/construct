package cf.construct.mobile.android

import kotlin.test.Test
import kotlin.test.assertNull

class DesignExtrasTest {
    @Test
    fun aReleaseBuildHidesThePlanTheTicketDetailsAndTheCollectionUntilTheComputerSendsThem() {
        assertNull(trackerExtras())
        assertNull(settingsExtras())
    }
}
