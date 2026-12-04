package cf.construct.mobile.core.database

import cf.construct.mobile.core.model.ChatRole

/** One line of a chat as the copy holds it. [time] is null for a line copied before the copy kept times. */
internal class StoredLine(
    val position: Long,
    val role: ChatRole,
    val text: String,
    val time: String?,
)

/** A turn the person or the model said on the phone that the computer does not hold yet. [time] is RFC 3339, UTC. */
class PendingTurn(
    val role: ChatRole,
    val time: String,
    val text: String,
)

/**
 * What the phone has still to send into one chat. [turns] are the lines after the first [sent] ones, which the
 * computer holds; [seen] is the time of the last of those, or null when it holds none. [phone] is whether the chat
 * began on the phone.
 */
class PendingChat(
    val id: String,
    val phone: Boolean,
    val sent: Int,
    val seen: String?,
    val turns: List<PendingTurn>,
)

/** A delete the person made on the phone that the computer has not taken yet. */
class PendingDelete(
    val id: String,
    val time: String,
)

/** The row of a chat that the phone's own writes and deletes look at. */
internal class ChatRow(
    val origin: String,
    val deletedAt: String?,
    val sent: Int,
)
