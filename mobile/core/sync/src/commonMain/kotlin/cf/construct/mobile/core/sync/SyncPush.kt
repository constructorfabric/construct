package cf.construct.mobile.core.sync

import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.FORMAT_TYPES
import cf.construct.mobile.core.database.FORMAT_WORDS
import cf.construct.mobile.core.model.WaitingAct

/**
 * Sends what the person did on the phone to the computer, before the copy is read: the objects of each of [sources],
 * and to a computer before format 8 the presses on suggestions by their own commands.
 *
 * What is sent is written down after each answer, so a sync that is cut sends nothing twice and loses nothing: an
 * object whose answer was lost is sent again, and the computer does nothing for it.
 */
internal class SyncPush(
    private val channel: ComputerChannel,
    private val copy: CopyStore,
    private val sources: List<SyncSource>,
) {
    /** Sends everything the computer takes. True when it took something, so what it holds (and its tokens) changed. */
    fun run(check: Check): Boolean {
        val acts = check.format >= FORMAT_ACT && sendActs(check.format)
        return channel.sendObjects(sources, check) || acts
    }

    /** The presses that go by a command, the oldest first. One the computer cannot take now stops the rest of them. */
    private fun sendActs(format: Int): Boolean {
        var took = false
        for (waiting in stored { copy.suggestionActs() }.filter { it.goesAsCommand(format) }) {
            val answer = channel.act(waiting, format)
            if (!stored { copy.write(waiting, answer) }) break
            if (answer !is ActAnswer.Refused && answer != ActAnswer.Working) took = true
        }
        return took
    }
}

/** False for a press that was refused, and for one that does not go to a computer of this [format] by a command. */
private fun WaitingAct.goesAsCommand(format: Int): Boolean {
    // The person's words wait for a computer that takes them.
    val wordsWait = act.words.isNotEmpty() && format < FORMAT_WORDS
    // A press with an id goes as an object of its type.
    val asObject = press.isNotEmpty() && format >= FORMAT_TYPES
    return refused == null && !wordsWait && !asObject
}
