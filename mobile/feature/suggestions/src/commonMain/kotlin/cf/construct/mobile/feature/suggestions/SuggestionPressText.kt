package cf.construct.mobile.feature.suggestions

import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.Suggestion
import cf.construct.mobile.core.model.SuggestionAct

/** The option that keeps the suggestion in Memory as the person's own item. */
internal const val ADD_ITEM = "add_item"

/** What the person's press waits for, in words. */
internal fun waitingText(
    act: SuggestionAct,
    suggestion: Suggestion,
): String =
    when (act.kind) {
        ActKind.CLOSE -> "Close"
        ActKind.DISMISS -> "Dismiss"
        ActKind.INSTRUCT, ActKind.REPLY -> "Your message"
        ActKind.RUN -> suggestion.choices.firstOrNull { it.id == act.option }?.label ?: "Run"
    }

/** When the computer does what waits. An item is planned with the person's model, which takes a while. */
internal fun waitingNote(act: SuggestionAct): String =
    if (act.option == ADD_ITEM) {
        "The computer adds it to your Memory. This can take up to a minute."
    } else {
        "It goes at the next sync, and the computer does it then."
    }

/** The computer's refusal in plain words. A reason the phone has no word for is not shown as it came. */
internal fun refusalText(reason: String): String =
    when (reason) {
        "suggestions unavailable" -> "Construct cannot run suggestions on the computer now."
        "finished" -> "This suggestion has a final message already."
        "no run" -> "The computer cannot run that option."
        "busy" -> "Construct is working on this one already. Send your message when it has ended."
        "no open suggestion" -> "This suggestion is closed on the computer."
        "has option" -> "Construct can run an option for this one now. Use its button."
        "no run to reply to" -> "There is no run to go on with."
        "reply elsewhere" -> "A newer suggestion covers the same time. Reply to that one."
        "not kept" -> "Construct could not add it to your Memory. Try again."
        "no folder" -> "The computer has no folder to run it in."
        else -> "The computer did not take it."
    }
