package cf.construct.mobile.feature.suggestions

import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.MAX_WORDS
import cf.construct.mobile.core.model.SuggestionGroup

/** What a row of the list says besides its title, in the order of what matters most. */
enum class RowNote { NONE, WORKING, PARTLY_SUBMITTED, NOTHING_SUBMITTED, NOT_CONFIRMED }

/** One suggestion in the list: the title, where it was seen, and a note when its run needs a look. */
data class SuggestionRow(
    val id: String,
    val title: String,
    /** "Seen in Claude Code, 2 h ago", or "From your Time tracker, 2 h ago". */
    val where: String,
    val note: RowNote,
    /** True while the person's press on it waits for the computer. */
    val waiting: Boolean = false,
)

/** What Construct can do about a suggestion: the label of the option and what it does. */
data class SuggestionOption(
    val id: String,
    val label: String,
    val does: String,
)

/** A fact or a thing of the work the card is about: what it is ("Task", "Project") and its name. */
data class SuggestionKnown(
    val kind: String,
    val name: String,
)

/** The field for the person's words: what they are for ([kind], a reply or an instruction) and what the field says. */
data class SuggestionWords(
    val kind: ActKind,
    val label: String,
    val hint: String,
    val placeholder: String,
)

/**
 * The card of one suggestion, with every line already worded the way the computer's page words it, so the two phones
 * show the same text. A part that is empty is left off the card by the screen.
 */
data class SuggestionCard(
    val id: String,
    val title: String,
    /** "From Maria Ivanova", "Your idea" or "From your Time tracker". */
    val byline: String,
    val group: SuggestionGroup,
    val summary: String,
    /** "Seen in Claude Code, 2 h ago", or "Made 2 h ago" for the Time tracker. */
    val where: String,
    val quote: String,
    /** The names of the things of the person's profile the suggestion is linked to. */
    val linked: List<String>,
    val known: List<SuggestionKnown>,
    /** What the time lines are: those a press would add, or those no report says are in the tracker. Empty if none. */
    val timeNote: String,
    val timeLines: List<String>,
    val note: RowNote,
    /** Why the last run failed, on a card that is new again, or why the last reply to a finished run did. */
    val problem: String,
    /** What the run ended with, for a done card; empty when it said nothing. */
    val answer: String,
    /** The skills the finished run used; empty when it used none or the card is not done. */
    val skills: List<String>,
    /** What Construct can do, for a card that is new. */
    val options: List<SuggestionOption>,
    /** True when the computer shortened the text to send it. */
    val cut: Boolean,
    /** True when the person may close or dismiss it here: it is open and no run goes on it. */
    val canSettle: Boolean = false,
    /** True while the person's press on the card waits for the computer: the buttons are off. */
    val waiting: Boolean = false,
    /** What the person pressed and the computer has not taken yet, in words; empty when nothing waits. */
    val waitingFor: String = "",
    /** When the computer does what waits, in words; empty when nothing waits. */
    val waitingNote: String = "",
    /** The words that wait for the computer; empty when the press that waits has none. */
    val waitingWords: String = "",
    /** True while what waits is to be added as the person's item: the computer works on it for a while. */
    val adding: Boolean = false,
    /** Why the computer refused the last press, in words; empty when it did not. */
    val refused: String = "",
    /** The field for the person's words, or null when the computer takes none for this suggestion. */
    val words: SuggestionWords? = null,
    /** What the person has written in the field and not sent, or what the computer refused. */
    val draft: String = "",
) {
    /** True when there are more words than the computer takes. */
    val tooLong: Boolean get() = draft.length > MAX_WORDS

    /** What the field says when there are more words than the computer takes; empty when there are not. */
    val tooLongText: String
        get() = if (tooLong) "Construct takes $MAX_WORDS characters at most. This has ${draft.length}." else ""

    /** True when the words of the field can be sent. */
    val canSend: Boolean get() = words != null && !waiting && draft.isNotBlank() && !tooLong
}

/** What the page shows: the three lists with their counts, the chosen list, and the open card when there is one. */
data class SuggestionsState(
    val loading: Boolean = true,
    /** Why the last read failed; what is on screen stays beside it. */
    val failure: String? = null,
    /** True once the copy has been read, so an empty list means "nothing" and not "not read yet". */
    val read: Boolean = false,
    val group: SuggestionGroup = SuggestionGroup.NEW,
    val rows: List<SuggestionRow> = emptyList(),
    val newCount: Int = 0,
    val inProgressCount: Int = 0,
    val doneCount: Int = 0,
    val card: SuggestionCard? = null,
) {
    val total: Int get() = newCount + inProgressCount + doneCount
}
