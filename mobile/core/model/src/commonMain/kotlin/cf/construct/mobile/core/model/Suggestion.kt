package cf.construct.mobile.core.model

import kotlinx.serialization.Serializable

/** What a suggestion is about: a request somebody made of the person, or an idea of the computer's own. */
enum class SuggestionAsk { REQUEST, IDEA }

/** The three lists the page shows. A suggestion is in exactly one of them. */
enum class SuggestionGroup { NEW, IN_PROGRESS, DONE }

/** Where a run of an option is. */
enum class RunStatus { RUNNING, DONE, FAILED }

/** One thing the person can do with a suggestion: its [id] is the one the computer runs, [does] says what it does. */
@Serializable
data class SuggestionChoice(
    val id: String,
    val label: String,
    val does: String = "",
)

/** A thing of the person's profile that the suggestion is about, by its [id] and its [name]. */
@Serializable
data class SuggestionLink(
    val id: String,
    val name: String,
)

/** A fact the suggestion was made from: its [kind], its [name] and where it is ([link] is empty when unknown). */
@Serializable
data class SuggestionFact(
    val kind: String,
    val name: String,
    val link: String = "",
)

/** The task the suggestion made or is about, with the page of the task ([link] is empty when it is not known). */
@Serializable
data class SuggestionTask(
    val id: String,
    val link: String = "",
)

/**
 * A run of an option as the computer reports it. [message] is what the run ended with, or what it is doing; [skills]
 * are what it used; [began] is when it started (RFC 3339).
 */
@Serializable
data class SuggestionRun(
    val status: RunStatus,
    val option: String = "",
    val message: String = "",
    val skills: List<String> = emptyList(),
    val began: String = "",
)

/** Time the suggestion would log to [ticket] for [day] (`2026-12-01`), in [minutes]. */
@Serializable
data class SuggestionPending(
    val ticket: String,
    val day: String,
    val minutes: Int,
)

/** How much of the time a report logged: `all`, `partly`, `nothing` or `unknown`. */
const val LOGGED_ALL = "all"
const val LOGGED_PARTLY = "partly"
const val LOGGED_NOTHING = "nothing"
const val LOGGED_UNKNOWN = "unknown"

/** The computer's word for a suggestion the person has not closed. */
const val STATE_OPEN = "open"

/** The computer's word for a suggestion that is closed (done, or put away by the person). */
const val STATE_CLOSED = "closed"

/**
 * A suggestion of the computer, as the phone holds it. The text is the person's own: it is shown and never logged.
 * [cut] is true when the computer shortened it to send it.
 *
 * [state] is [STATE_OPEN] or [STATE_CLOSED]; a [run] may be going whatever the state is. [pending], [logged] and
 * [unsure] are only there for a suggestion that logs time.
 */
@Serializable
data class Suggestion(
    val id: String,
    val ask: SuggestionAsk = SuggestionAsk.REQUEST,
    val from: String = "",
    val what: String = "",
    val line: String = "",
    val source: String = "",
    val time: String = "",
    val quote: String = "",
    val state: String = STATE_OPEN,
    val choices: List<SuggestionChoice> = emptyList(),
    val links: List<SuggestionLink> = emptyList(),
    val facts: List<SuggestionFact> = emptyList(),
    val task: SuggestionTask? = null,
    val run: SuggestionRun? = null,
    val logged: String? = null,
    val pending: List<SuggestionPending> = emptyList(),
    val unsure: Boolean = false,
    val cut: Boolean = false,
) {
    /**
     * The list the suggestion is in, as the computer's page puts it: a run that goes makes it in progress, also when
     * the person closed it; a closed one, and one whose run is done, is done; every other is new.
     */
    val group: SuggestionGroup
        get() =
            when {
                run?.status == RunStatus.RUNNING -> SuggestionGroup.IN_PROGRESS
                state == STATE_CLOSED || run?.status == RunStatus.DONE -> SuggestionGroup.DONE
                else -> SuggestionGroup.NEW
            }
}

/** The suggestions of the computer in the order it gave them (the newest first), split into the three lists. */
fun List<Suggestion>.inGroup(group: SuggestionGroup): List<Suggestion> = filter { it.group == group }

/** How many suggestions are new: the number the phone shows next to the entry to the page. */
fun List<Suggestion>.newCount(): Int = count { it.group == SuggestionGroup.NEW }

/** What the person can press on a suggestion: close it, dismiss it, or run one of its options. */
enum class ActKind { CLOSE, DISMISS, RUN }

/** A press on a suggestion. [option] is the id of the option to run, and empty for a close or a dismiss. */
data class SuggestionAct(
    val kind: ActKind,
    val option: String = "",
)

/** A press the computer has not taken yet; [refused] is the computer's reason when it will not do it. */
data class WaitingAct(
    val suggestionId: String,
    val act: SuggestionAct,
    val refused: String? = null,
)
