package cf.construct.mobile.core.sync

import app.cash.sqldelight.db.QueryResult
import app.cash.sqldelight.db.SqlDriver
import cf.construct.mobile.core.model.ChatRole

/**
 * A line the person or the model said on the phone, written into the copy: the chat is made with the first line, and
 * each line has the time it was said. Only what the sync reads is seeded, the lines and their times. The title is the
 * first words, not the one the phone makes, and no turn record is written, because no sync test reads either. The
 * phone's own writer is internal to the database module and is tested there.
 */
internal fun SqlDriver.phoneSays(
    id: String,
    role: ChatRole,
    text: String,
    time: String,
    origin: String = "phone",
) {
    execute(null, "INSERT OR IGNORE INTO conversation(id, title, time, origin) VALUES (?, ?, ?, ?)", 4) {
        bindString(0, id)
        bindString(1, text.take(TITLE_LENGTH))
        bindString(2, time)
        bindString(3, origin)
    }
    val position =
        executeQuery(
            null,
            "SELECT COUNT(*) FROM message WHERE conversation_id = ?",
            { QueryResult.Value(if (it.next().value) it.getLong(0) ?: 0L else 0L) },
            1,
        ) { bindString(0, id) }.value
    execute(null, "INSERT INTO message VALUES (?, ?, ?, ?, ?)", 5) {
        bindString(0, id)
        bindLong(1, position)
        bindString(2, role.name)
        bindString(3, text)
        bindString(4, time)
    }
    execute(null, "UPDATE conversation SET time = ? WHERE id = ?", 2) {
        bindString(0, time)
        bindString(1, id)
    }
}
