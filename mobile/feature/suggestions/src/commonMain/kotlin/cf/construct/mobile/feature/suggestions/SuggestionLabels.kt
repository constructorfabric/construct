package cf.construct.mobile.feature.suggestions

import cf.construct.mobile.core.model.SuggestionGroup

/** The name of a list, on its chip. */
fun groupLabel(group: SuggestionGroup): String =
    when (group) {
        SuggestionGroup.NEW -> "New"
        SuggestionGroup.IN_PROGRESS -> "In progress"
        SuggestionGroup.DONE -> "Done"
    }

/** What an empty list says, when the other lists hold something. */
fun emptyText(group: SuggestionGroup): String =
    when (group) {
        SuggestionGroup.NEW -> "Nothing new"
        SuggestionGroup.IN_PROGRESS -> "Nothing in progress"
        SuggestionGroup.DONE -> "Nothing done yet"
    }

/** The title of the page when the copy holds no suggestion at all. */
const val NO_SUGGESTIONS_TITLE = "No suggestions"

/** What the page says under that title. */
const val NO_SUGGESTIONS_TEXT =
    "When someone asks you for something, or you say you will do it, Construct shows it here " +
        "with what it can do about it."

/** The line on a card the computer had to shorten to send it, so a person knows some of it is missing. */
const val CUT_NOTE = "The computer shortened this card to send it, so some of it is missing."

/** The options of a card that do not run the agent: Dismiss settles the suggestion, and Add as my item is the computer's. */
const val DISMISS_OPTION = "dismiss"
const val ADD_ITEM_OPTION = "add_item"

/** What the page says when a button of a card did not work; the reason follows. */
const val DISMISS_FAILED = "The suggestion could not be dismissed: "
const val ACTION_FAILED = "That did not work: "
