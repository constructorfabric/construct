package cf.construct.mobile.core.sync

import app.cash.sqldelight.driver.jdbc.sqlite.JdbcSqliteDriver
import cf.construct.mobile.core.connection.ComputerAccess
import cf.construct.mobile.core.connection.ComputerChannel
import cf.construct.mobile.core.connection.ComputerReach
import cf.construct.mobile.core.connection.PHONE_PROTOCOL
import cf.construct.mobile.core.connection.PhoneConnection
import cf.construct.mobile.core.connection.phoneConnectionOver
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.sql.ConstructDatabase
import cf.construct.mobile.core.keys.fakePairingSecret
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import org.junit.After
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.rules.TemporaryFolder
import kotlin.test.Test

/** The types of the chats: what is asked of them is told by the type, and anything else by its command. */
internal val CHAT_TYPES = setOf(CHAT_TYPE, LINE_TYPE, TURNS_TYPE, DELETE_TYPE)

/**
 * What the tests against the agent's own test program share: the program, a phone that pairs with it, and the copy the
 * phone's engine writes. They run when `CONSTRUCT_PHONE_PAIRING_EXAMPLE` names the built program (`cargo build -p
 * construct-agent --example phone_pairing`), and are skipped otherwise.
 */
abstract class RealAgentTest {
    @get:Rule
    val folder = TemporaryFolder()

    private val binary = System.getenv("CONSTRUCT_PHONE_PAIRING_EXAMPLE")
    private val started = mutableListOf<RealAgent>()
    protected val driver = JdbcSqliteDriver(JdbcSqliteDriver.IN_MEMORY).also { ConstructDatabase.Schema.create(it) }
    protected val copy = CopyStore(driver)

    /** What a phone keeps of its pairing: shared by the connections of one test, as the app has one. */
    private val secret = fakePairingSecret { false }

    /** The commands each sync asked, to see what a sync read; what is asked of the chats is told by their type. */
    protected val asked = mutableListOf<String>()
    protected lateinit var phone: PhoneConnection
    protected lateinit var engine: SyncEngine

    @Before
    fun setUp() {
        assumeTrue("CONSTRUCT_PHONE_PAIRING_EXAMPLE is not set", binary != null)
        phone = connection()
        engine = SyncEngine(counting(phone), copy)
    }

    @After
    fun tearDown() = started.forEach { it.stop() }

    protected fun connection(version: Int = PHONE_PROTOCOL): PhoneConnection =
        phoneConnectionOver(
            JvmPhoneTransport(),
            secret,
            networkAvailable = { true },
            protocolVersion = version,
            adoptComputer = copy::adoptComputer,
            removeComputerCopy = copy::removeComputerCopy,
        )

    protected fun counting(inner: ComputerAccess) =
        object : ComputerAccess {
            override suspend fun <T> reach(block: (ComputerChannel) -> T): ComputerReach<T> =
                inner.reach { channel ->
                    block(
                        object : ComputerChannel by channel {
                            override fun ask(request: JsonObject): JsonObject {
                                asked += request.text("type")?.takeIf { it in CHAT_TYPES } ?: request.text("cmd")!!
                                return channel.ask(request)
                            }
                        },
                    )
                }
        }

    protected fun start(
        name: String,
        data: MadeUpData,
        port: Int = RealAgent.freePort(),
        dir: java.io.File = folder.newFolder(name),
    ) = RealAgent(binary!!, dir, data.file, port).also { started += it }

    protected fun data(name: String) = MadeUpData(folder.newFile("$name.json"))

    protected fun pair(agent: RealAgent) = runBlocking { phone.pairByQr(agent.payload, "Test phone") }

    protected fun sync() = runBlocking { engine.sync() }
}
