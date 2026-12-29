package cf.construct.mobile.core.database

import app.cash.sqldelight.db.QueryResult
import app.cash.sqldelight.db.SqlDriver
import app.cash.sqldelight.driver.jdbc.sqlite.JdbcSqliteDriver
import cf.construct.mobile.core.database.sql.ConstructDatabase
import kotlin.test.Test
import kotlin.test.assertEquals

/**
 * What came from a computer goes when the computer erases it, or another one is paired. The tables are read from the
 * schema, so a table made for a new type of the sync that nothing empties fails here.
 */
class CopyRemovalTest {
    private val driver = JdbcSqliteDriver(JdbcSqliteDriver.IN_MEMORY).also { ConstructDatabase.Schema.create(it) }
    private val store = CopyStore(driver)

    /** The chats of the phone itself stay on it. */
    private val chats = setOf("conversation", "message", "chat_record")

    private fun SqlDriver.texts(
        sql: String,
        column: Int = 0,
    ): List<String> =
        executeQuery(null, sql, { cursor ->
            val rows = mutableListOf<String>()
            while (cursor.next().value) rows += cursor.getString(column).orEmpty()
            QueryResult.Value(rows)
        }, 0).value

    private fun tables() =
        driver.texts("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'") - chats

    private fun rows() = tables().associateWith { driver.texts("SELECT count(*) FROM $it").single().toInt() }

    @Test
    fun noTableKeepsWhatCameFromAComputer() {
        val removals =
            listOf({ store.reset("marker") }, { store.adoptComputer("B") }, { store.removeComputerCopy() }, {
                store.deleteEverything()
            })
        for (removal in removals) {
            for (table in tables()) {
                val columns = driver.texts("PRAGMA table_info($table)", column = 1)
                driver.execute(null, "INSERT INTO $table VALUES (${columns.joinToString { "1" }})", 0)
            }
            assertEquals(setOf(1), rows().values.toSet())
            removal()
            // The record of the sync is begun again, for the next computer.
            assertEquals(emptyMap(), rows().filter { (table, count) -> count > 0 && table != "sync" })
            driver.execute(null, "DELETE FROM sync", 0)
        }
    }
}
