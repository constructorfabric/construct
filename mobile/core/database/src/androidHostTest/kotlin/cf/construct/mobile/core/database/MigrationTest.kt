package cf.construct.mobile.core.database

import app.cash.sqldelight.driver.jdbc.sqlite.JdbcSqliteDriver
import cf.construct.mobile.core.database.sql.ConstructDatabase
import cf.construct.mobile.core.model.ActKind
import cf.construct.mobile.core.model.ChatMessage
import cf.construct.mobile.core.model.ChatRole
import cf.construct.mobile.core.model.ConversationSummary
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.SuggestionAct
import cf.construct.mobile.core.model.WaitingAct
import kotlinx.serialization.json.JsonPrimitive
import java.io.File
import java.util.Properties
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class MigrationTest {
    /** A database file as the first version of the schema made it, with rows in it. */
    private fun versionOneFile(): File {
        val file = File.createTempFile("copy", ".db")
        file.deleteOnExit()
        File("src/commonMain/sqldelight/databases/1.db").copyTo(file, overwrite = true)
        val driver = JdbcSqliteDriver("jdbc:sqlite:${file.path}")
        listOf(
            "INSERT INTO conversation VALUES ('c1', 'Plan my week', '2026-01-01T18:30:00Z')",
            "INSERT INTO message VALUES ('c1', 0, 'USER', 'Plan my week')",
            "INSERT INTO message VALUES ('c1', 1, 'ASSISTANT', 'Start on Monday.')",
            "INSERT INTO fact VALUES ('f1', 'ROLE', 'title', '\"Mobile developer\"', '2026-01-01T08:00:00Z', NULL)",
            "INSERT INTO sync(id, synced_at) VALUES (1, '2026-01-02T10:00:00Z')",
            "PRAGMA user_version = 1",
        ).forEach { driver.execute(null, it, 0) }
        driver.close()
        return file
    }

    @Test
    fun storedRowsSurviveTheMigrationAndTheNewColumnWorks() {
        // Opening a file that holds version 1 with the schema is what upgrades it, as on a phone.
        val driver = JdbcSqliteDriver("jdbc:sqlite:${versionOneFile().path}", Properties(), ConstructDatabase.Schema)
        val store = CopyStore(driver)

        assertEquals(
            listOf(ConversationSummary("c1", "Plan my week", "2026-01-01T18:30:00Z", preview = "Start on Monday.")),
            store.conversations(),
        )
        assertEquals("computer", store.conversationOrigin("c1"))
        assertEquals(emptyList(), store.chatRecords("c1"))
        assertEquals(
            listOf(ChatMessage(ChatRole.USER, "Plan my week"), ChatMessage(ChatRole.ASSISTANT, "Start on Monday.")),
            store.messages("c1"),
        )
        // The old four-category fact did not come along: the profile of the computer replaces it.
        assertEquals(MemoryFacts(emptyList(), null), store.facts())
        assertEquals("2026-01-02T10:00:00Z", store.lastSync())
        assertNull(store.memoryVersion())

        val thing = MemoryFact("t1", "project", "project", JsonPrimitive("Atlas"), "2026-01-01T08:00:00Z")
        store.saveFacts(MemoryFacts(listOf(thing), 4L))
        assertEquals(4L, store.memoryVersion())
        driver.close()
    }

    /** A file as the third version made it: a chat of the computer, a chat of the phone and its record, and a sync. */
    private fun versionThreeFile(): File {
        val file = versionOneFile()
        val driver = JdbcSqliteDriver("jdbc:sqlite:${file.path}")
        ConstructDatabase.Schema.migrate(driver, 1, 3)
        listOf(
            "INSERT INTO conversation VALUES ('p1', 'Mine', '2026-01-03T09:00:00Z', 'phone')",
            "INSERT INTO message VALUES ('p1', 0, 'USER', 'Mine')",
            "INSERT INTO chat_record VALUES ('p1', 0, 'a record of the phone')",
            "UPDATE sync SET memory_version = 5",
            "PRAGMA user_version = 3",
        ).forEach { driver.execute(null, it, 0) }
        driver.close()
        return file
    }

    @Test
    fun theFourthVersionKeepsTheChatsStartedOnThePhoneAndStartsWithNoComputer() {
        val driver = JdbcSqliteDriver("jdbc:sqlite:${versionThreeFile().path}", Properties(), ConstructDatabase.Schema)
        val store = CopyStore(driver)

        assertEquals(listOf("p1", "c1"), store.conversations().map { it.id })
        assertEquals("phone", store.conversationOrigin("p1"))
        assertEquals(listOf(ChatMessage(ChatRole.USER, "Mine")), store.messages("p1"))
        assertEquals(listOf("a record of the phone"), store.chatRecords("p1"))
        assertEquals(emptyList(), store.facts().facts)
        assertEquals(SyncRecord(syncedAt = "2026-01-02T10:00:00Z"), store.syncRecord())
        assertNull(store.memoryVersion())

        // A copy made before this version has no computer, takes the first one it pairs with and keeps what it holds.
        store.adoptComputer("A")
        assertEquals("A", store.syncRecord().computer)
        store.saveFacts(
            MemoryFacts(
                listOf(MemoryFact("t1", "project", "project", JsonPrimitive("Atlas"), "2026-01-01T08:00:00Z")),
                1L,
            ),
        )
        assertEquals(1, store.facts().facts.size)
        // After another computer, the phone's chat is still there, and the old copy of the computer is not.
        store.adoptComputer("B")
        assertEquals(listOf("p1"), store.conversations().map { it.id })
        assertTrue(store.facts().facts.isEmpty())
        driver.close()
    }

    /** A file as the fourth version made it: old facts, the token that stood for them, and a copy from a computer. */
    private fun versionFourFile(): File {
        val file = versionThreeFile()
        val driver = JdbcSqliteDriver("jdbc:sqlite:${file.path}")
        ConstructDatabase.Schema.migrate(driver, 3, 4)
        listOf(
            "INSERT INTO fact VALUES ('f2', 'SKILL', 'skills', '\"Rust\"', '2026-01-01T08:01:00Z', 'editor')",
            "UPDATE sync SET computer = 'A', facts_token = 'tf1', chats_token = 'tc1', first_copy_done = 1",
            "PRAGMA user_version = 4",
        ).forEach { driver.execute(null, it, 0) }
        driver.close()
        return file
    }

    @Test
    fun aCopyWithOldFactsMigratesToTheProfileAndKeepsNoneOfThem() {
        val driver = JdbcSqliteDriver("jdbc:sqlite:${versionFourFile().path}", Properties(), ConstructDatabase.Schema)
        val store = CopyStore(driver)

        // The old table is gone, so no old fact can sit beside the profile.
        val tables = mutableListOf<String>()
        driver.executeQuery(
            null,
            "SELECT name FROM sqlite_master WHERE type = 'table'",
            { cursor ->
                while (cursor.next().value) tables += cursor.getString(0).orEmpty()
                app.cash.sqldelight.db.QueryResult.Unit
            },
            0,
        )
        assertFalse("fact" in tables, tables.toString())
        // None of the old facts is there, and the profile has no things, links or sources yet.
        assertEquals(MemoryFacts(emptyList(), null), store.facts())
        // The copy forgot the token of the facts, so the next sync copies the profile whole; the rest stays. The
        // token of the chats goes with the next version, which reads every chat again (the test below).
        val record = store.syncRecord()
        assertNull(record.factsToken)
        assertNull(record.chatsToken)
        assertEquals("A", record.computer)
        assertTrue(record.firstCopyDone)
        assertEquals(listOf("p1", "c1"), store.conversations().map { it.id })
        assertEquals(listOf("a record of the phone"), store.chatRecords("p1"))
        driver.close()
    }

    /**
     * A file as the sixth version made it: the chats of version four and another chat of the phone, with a real
     * record, and the tokens the sync keeps.
     */
    private fun versionSixFile(): File {
        val file = versionFourFile()
        val driver = JdbcSqliteDriver("jdbc:sqlite:${file.path}")
        ConstructDatabase.Schema.migrate(driver, 4, 6)
        val record =
            """{"kind":"turn","tool":"chat","session":"p2","time":"2026-01-04T09:00:00Z","folder":"","role":"user",""" +
                """"text":"Also mine"}"""
        listOf(
            "INSERT INTO conversation(id, title, time, origin) " +
                "VALUES ('p2', 'Also mine', '2026-01-04T09:00:00Z', 'phone')",
            "INSERT INTO message VALUES ('p2', 0, 'USER', 'Also mine')",
            "INSERT INTO chat_record VALUES ('p2', 0, '$record')",
            "UPDATE sync SET facts_token = 'facts-before', chats_token = 'chats-before'",
            "PRAGMA user_version = 6",
        ).forEach { driver.execute(null, it, 0) }
        driver.close()
        return file
    }

    @Test
    fun theSeventhVersionKeepsEveryLineAndTakesTheLinesOfTheComputerAsSent() {
        val driver = JdbcSqliteDriver("jdbc:sqlite:${versionSixFile().path}", Properties(), ConstructDatabase.Schema)
        val store = CopyStore(driver)

        // Nothing that was there is lost, and the chats of the phone are still the phone's.
        assertEquals(listOf("p2", "p1", "c1"), store.conversations().map { it.id })
        assertEquals(listOf(ChatMessage(ChatRole.USER, "Also mine")), store.messages("p2"))
        assertEquals(listOf("a record of the phone"), store.chatRecords("p1"))
        assertEquals("phone", store.conversationOrigin("p2"))
        assertEquals(
            listOf(ChatMessage(ChatRole.USER, "Plan my week"), ChatMessage(ChatRole.ASSISTANT, "Start on Monday.")),
            store.messages("c1"),
        )

        // The two lines of the chat of the computer are the computer's; they have no time, so the sync reads the chat
        // again whole, and it does so even if the computer has changed nothing: the chats token is gone, and the
        // others stay. The chats of the phone have sent nothing.
        assertNull(store.syncRecord().chatsToken)
        assertEquals("facts-before", store.syncRecord().factsToken)
        val held = store.heldChats().associateBy { it.id }
        assertEquals(2, held.getValue("c1").items)
        assertFalse(held.getValue("c1").timed)
        assertFalse(held.getValue("c1").kept)
        assertEquals(0, held.getValue("p2").items)
        assertTrue(held.getValue("p2").kept)
        assertFalse(store.hasTimes("c1"))

        // A line of the phone takes the time of its record. A record that is not a turn gives none, and then the line
        // is not sent: nothing is parsed out of the record that is not meant to be.
        val pending = checkNotNull(store.pendingChat("p2"))
        assertNull(pending.seen)
        assertEquals(listOf("2026-01-04T09:00:00Z"), pending.turns.map { it.time })
        assertEquals(listOf("Also mine"), pending.turns.map { it.text })
        assertNull(store.pendingChat("p1"))
        assertNull(store.pendingChat("c1"))
        driver.close()
    }

    /** A file as the seventh version made it: the sixth version's copy, brought up by its own migration. */
    private fun versionSevenFile(): File {
        val file = versionSixFile()
        val driver = JdbcSqliteDriver("jdbc:sqlite:${file.path}")
        ConstructDatabase.Schema.migrate(driver, 6, 7)
        listOf(
            "UPDATE sync SET facts_token = 'facts-seven', chats_token = 'chats-seven'",
            "UPDATE sync SET dashboard_token = 'dashboard-seven'",
            "PRAGMA user_version = 7",
        ).forEach { driver.execute(null, it, 0) }
        driver.close()
        return file
    }

    @Test
    fun theEighthVersionAddsTheSuggestionsEmptyAndLeavesEveryTokenAndChatAsItWas() {
        val driver = JdbcSqliteDriver("jdbc:sqlite:${versionSevenFile().path}", Properties(), ConstructDatabase.Schema)
        val store = CopyStore(driver)

        // There are none yet and no token, so the next sync reads them whatever else it finds unchanged.
        assertEquals(emptyList(), store.suggestions())
        val record = store.syncRecord()
        assertNull(record.suggestionsToken)
        assertEquals("facts-seven", record.factsToken)
        assertEquals("chats-seven", record.chatsToken)
        assertEquals("dashboard-seven", record.dashboardToken)
        assertEquals("A", record.computer)
        assertEquals(listOf("p2", "p1", "c1"), store.conversations().map { it.id })
        driver.close()
    }

    @Test
    fun theNinthVersionKeepsAPressThatWaitsAndReadsTheSuggestionsAgain() {
        val file = versionSevenFile()
        JdbcSqliteDriver("jdbc:sqlite:${file.path}").let { old ->
            ConstructDatabase.Schema.migrate(old, 7, 9)
            listOf(
                "UPDATE sync SET suggestions_token = 'suggestions-nine', facts_token = 'facts-nine'",
                "INSERT INTO suggestion VALUES (0, 's1', " +
                    """'{"id":"s1","what":"Send the deck",""" +
                    """"run":{"status":"FAILED","began":"2026-01-01T00:00:00Z"}}')""",
                "INSERT INTO suggestion_act VALUES ('s1', 'RUN', 'do_it', 't1', NULL)",
                "PRAGMA user_version = 9",
            ).forEach { old.execute(null, it, 0) }
            old.close()
        }
        val driver = JdbcSqliteDriver("jdbc:sqlite:${file.path}", Properties(), ConstructDatabase.Schema)
        val store = CopyStore(driver)

        assertEquals(listOf(WaitingAct("s1", SuggestionAct(ActKind.RUN, "do_it"))), store.suggestionActs())
        assertEquals(listOf("Send the deck"), store.suggestions().map { it.what })
        val record = store.syncRecord()
        assertNull(record.suggestionsToken)
        assertEquals("facts-nine", record.factsToken)
        assertEquals(0, record.computerFormat)
        driver.close()
    }

    @Test
    fun theEleventhVersionHasNoTokenOfATypeAndKeepsTheOthers() {
        val file = versionSevenFile()
        JdbcSqliteDriver("jdbc:sqlite:${file.path}").let { old ->
            ConstructDatabase.Schema.migrate(old, 7, 10)
            old.execute(null, "UPDATE sync SET suggestions_token = 'suggestions-ten'", 0)
            old.execute(null, "PRAGMA user_version = 10", 0)
            old.close()
        }
        val driver = JdbcSqliteDriver("jdbc:sqlite:${file.path}", Properties(), ConstructDatabase.Schema)
        val store = CopyStore(driver)

        assertNull(store.typeToken("gts.a.v1~"))
        assertEquals("suggestions-ten", store.syncRecord().suggestionsToken)
        store.applySync(CopyUpdate("A", "t", null, types = listOf(TypeUpdate("gts.a.v1~", "one") {}), format = 8))
        assertEquals("one", store.typeToken("gts.a.v1~"))
        driver.close()
    }
}
