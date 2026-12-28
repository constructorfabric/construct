package cf.construct.mobile.feature.memory

import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Spacing

/** The gaps of the Memory pages of the design that are no step of [Spacing]. */
internal object MemoryGaps {
    val none = 0.dp

    /** Between two cards of a section and two metrics, and the space above and under a line of details. */
    val cards = 10.dp

    /** The space above and under the content of a card of the list, and above the head of a card of a page. */
    val card = 14.dp

    /** Between the parts of a card of the list. */
    val parts = 6.dp

    /** The space the design leaves above and under a list of details. */
    val details = 15.dp

    /** The space above and under a row. */
    val row = 11.dp

    /** Between the text of an entry and its quiet line. */
    val entry = 5.dp

    /** Between two lines of one part. */
    val lines = 2.dp

    /** How far from the side of a card the line between two linked things, and between two tools, begins. */
    val relatedInset = 64.dp
    val toolInset = 60.dp
}
