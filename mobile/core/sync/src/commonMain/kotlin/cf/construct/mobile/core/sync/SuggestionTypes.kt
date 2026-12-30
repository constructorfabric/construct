package cf.construct.mobile.core.sync

import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.WaitingAct
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/** A suggestion of the computer. */
internal const val CARD_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.suggestion.card.v1~"

/** What the person pressed on a suggestion. The id of the object is the id of the press. */
internal const val ACTION_TYPE = "gts.cf.construct.core.synced.v1~cf.construct.suggestion.action.v1~"

/** The suggestions of the computer: one small list, read whole. */
internal class SuggestionCards(
    private val copy: CopyStore,
) : SyncType {
    override val id = CARD_TYPE

    override fun keptToken(): String? = copy.typeToken(CARD_TYPE)

    override fun read(
        objects: List<SyncedObject>,
        more: TypeReader,
    ): () -> Unit {
        val cards = objects.mapNotNull { suggestion(it.id, it.body) }
        return { copy.replaceSuggestions(cards) }
    }
}

/** The presses on them that wait. One from before the presses had ids goes by the older command (see [SyncPush]). */
internal class SuggestionActions(
    private val copy: CopyStore,
) : SyncSource {
    override val id = ACTION_TYPE

    private fun acts() = copy.suggestionActs().filter { it.refused == null && it.press.isNotEmpty() }

    override fun waiting(): Sequence<SyncedObject> = acts().map(::actionOf).asSequence()

    override fun answered(
        sent: SyncedObject,
        answer: PutAnswer,
    ): Boolean {
        val waiting = acts().firstOrNull { it.press == sent.id } ?: return true
        val meaning =
            when (answer) {
                is PutAnswer.Taken -> if (answer.type == CARD_TYPE) done(answer.now) else ActAnswer.Taken
                PutAnswer.Unread -> ActAnswer.Taken
                is PutAnswer.Failed -> notDone(answer.reason, withWords = waiting.act.words.isNotEmpty())
            }
        return copy.write(waiting, meaning)
    }
}

/** What the computer did, from the card it keeps [now]; one the phone cannot read comes with the list. */
private fun done(now: SyncedObject?): ActAnswer {
    if (now == null) return ActAnswer.Done(null)
    return suggestion(now.id, now.body)?.let { ActAnswer.Done(it) } ?: ActAnswer.Taken
}

private fun actionOf(waiting: WaitingAct): SyncedObject {
    val act = waiting.act
    val body =
        buildJsonObject {
            put("suggestion", waiting.suggestionId)
            put("act", act.kind.name.lowercase())
            when (act.kind) {
                ActKind.RUN -> put("option", act.option)
                ActKind.INSTRUCT, ActKind.REPLY -> put("words", act.words)
                ActKind.CLOSE, ActKind.DISMISS -> Unit
            }
        }
    return SyncedObject(waiting.press, body)
}

/** Writes down what became of a press. False when the computer cannot take it now: it and the ones after it wait. */
internal fun CopyStore.write(
    waiting: WaitingAct,
    answer: ActAnswer,
): Boolean {
    // Before the card is written: a copy that is lost between the two only reads the list once more.
    if (answer is ActAnswer.Done || answer == ActAnswer.Taken) readSuggestionsAgain(CARD_TYPE)
    when (answer) {
        is ActAnswer.Done -> suggestionActDone(waiting.suggestionId, answer.now)
        ActAnswer.Taken -> suggestionActTaken(waiting.suggestionId)
        is ActAnswer.Refused -> suggestionActRefused(waiting.suggestionId, answer.reason)
        ActAnswer.Working -> Unit
        ActAnswer.Unavailable -> return false
    }
    return true
}
