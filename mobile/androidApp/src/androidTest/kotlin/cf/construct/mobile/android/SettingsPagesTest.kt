package cf.construct.mobile.android

import android.graphics.Bitmap
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.test.platform.app.InstrumentationRegistry
import cf.construct.mobile.core.designsystem.DesignTopBar
import cf.construct.mobile.feature.settings.SettingsActions
import cf.construct.mobile.feature.settings.SettingsOptions
import cf.construct.mobile.feature.settings.SettingsScreen
import cf.construct.mobile.feature.settings.SettingsState
import cf.construct.mobile.feature.status.ComputerOperation
import cf.construct.mobile.feature.status.ConnectionStatus
import cf.construct.mobile.feature.status.ConnectionStatusKind
import cf.construct.mobile.feature.status.SyncState
import org.junit.Rule
import java.io.File
import kotlin.test.Test

/**
 * The Settings list and the pages below it as the design draws them, on the emulator and without a computer: the list
 * with its Status row and its footer, the Model, Appearance and Your data pages, and the Status page of a connected
 * computer and of one that does not answer. A run that passes `settingsTheme` also saves a picture of each page for
 * the pull request; the theme is the emulator's own.
 */
class SettingsPagesTest {
    @get:Rule
    val compose = createComposeRule()

    private val theme = InstrumentationRegistry.getArguments().getString("settingsTheme")

    private val saved =
        SettingsState(
            loading = false,
            address = "https://api.openai.com/v1",
            model = "gpt-5",
            keyIsSet = true,
        )

    private fun showSettings(connected: Boolean) {
        val kind = if (connected) ConnectionStatusKind.Connected else ConnectionStatusKind.NoNetwork
        val connection = ConnectionStatus(kind)
        compose.setContent {
            ConstructTheme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    Column {
                        DesignTopBar(title = "Settings")
                        SettingsScreen(
                            state = saved,
                            actions = SettingsActions({ _, _ -> }, {}, {}, {}, {}),
                            options =
                                SettingsOptions(
                                    onDeleteChats = {},
                                    version = "0.1.6",
                                    connected = connected,
                                ),
                            statusRow = { StatusSettingsRow(connection) {} },
                        )
                    }
                }
            }
        }
    }

    private fun showStatus(connection: ConnectionStatus) {
        compose.setContent {
            ConstructTheme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    Column {
                        DesignTopBar(title = "Status", onBack = {})
                        ComputerScreen(
                            connection,
                            SyncState(known = true, lastSyncedAt = "2026-12-08T09:30:00Z"),
                            ComputerOperation(),
                            open = {},
                            retry = {},
                            syncNow = {},
                            unpair = {},
                        )
                    }
                }
            }
        }
    }

    private fun row(title: String) = compose.onNode(hasText(title) and hasClickAction())

    private fun back() = compose.onNodeWithContentDescription("Back").performClick()

    private fun shot(name: String) {
        if (theme == null) return
        compose.waitForIdle()
        val folder =
            File(
                checkNotNull(InstrumentationRegistry.getInstrumentation().targetContext.getExternalFilesDir(null)),
                "settings-shots",
            ).apply { mkdirs() }
        val bitmap = capture().asAndroidBitmap()
        File(folder, "$theme-$name.png").outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    /** A slow emulator can miss the capture's deadline or get no frame; the picture is taken again a few times. */
    private fun capture(): ImageBitmap {
        var last: Throwable? = null
        repeat(CAPTURE_TRIES) {
            val taken = runCatching { compose.onRoot().captureToImage() }
            taken.getOrNull()?.let { return it }
            last = taken.exceptionOrNull()
            Thread.sleep(CAPTURE_PAUSE_MS)
        }
        throw checkNotNull(last)
    }

    @Test
    fun theListHasTheConstructGroupTheAppGroupAndTheFooter() {
        showSettings(connected = true)
        row("Model").assertIsDisplayed()
        row("Status").assertIsDisplayed()
        compose.onNodeWithText("Construct agent on your computer").assertIsDisplayed()
        compose.onNodeWithText("Running").assertIsDisplayed()
        row("Appearance").assertIsDisplayed()
        row("Your data").assertIsDisplayed()
        compose.onNodeWithText("Construct 0.1.6 · Connected to your computer").assertIsDisplayed()
        // What a release build keeps hidden, and what the design does not have.
        compose.onNodeWithText("Collection").assertDoesNotExist()
        compose.onNodeWithText("Dashboard").assertDoesNotExist()
        compose.onNodeWithText("Delete everything").assertDoesNotExist()
        shot("settings")
    }

    @Test
    fun theFooterOnlySaysTheVersionWhenTheComputerDoesNotAnswer() {
        showSettings(connected = false)
        compose.onNodeWithText("Construct 0.1.6").assertIsDisplayed()
        compose.onNodeWithText("Not reachable").assertIsDisplayed()
        compose.onAllNodesWithText("Connected to your computer", substring = true).assertCountEquals(0)
    }

    @Test
    fun theModelPageHasTestAndSaveSideBySideAndARedRemoveKey() {
        showSettings(connected = true)
        row("Model").performClick()
        compose.onNodeWithText("Address").assertIsDisplayed()
        compose.onNodeWithTag("settings-test").assertIsDisplayed()
        compose.onNodeWithTag("settings-save").assertIsDisplayed()
        compose.onNodeWithTag("settings-remove-key").assertIsDisplayed()
        shot("model")
        back()
        row("Model").assertIsDisplayed()
    }

    @Test
    fun theAppearanceAndDataPagesOpenFromTheAppGroup() {
        showSettings(connected = true)
        row("Appearance").performClick()
        compose.onNodeWithText("Match your phone").assertIsDisplayed()
        shot("appearance")
        back()

        row("Your data").performClick()
        compose.onNodeWithText("Delete all chats").assertIsDisplayed()
        shot("data")
        back()
        row("Your data").assertIsDisplayed()
    }

    @Test
    fun theStatusPageOfAConnectedComputerNamesTheAgentAndTheConnection() {
        showStatus(ConnectionStatus(ConnectionStatusKind.Connected, endpoint = "192.168.1.20:4510"))
        compose.onNodeWithText("Construct agent").assertIsDisplayed()
        compose.onNodeWithText("Everything is working").assertIsDisplayed()
        compose.onNodeWithText("Running").assertIsDisplayed()
        compose.onNodeWithText("Paired computer").assertIsDisplayed()
        compose.onNodeWithText("192.168.1.20:4510").assertIsDisplayed()
        compose.onNodeWithText("Connection").assertIsDisplayed()
        compose.onNodeWithText("Sync now").assertIsDisplayed()
        shot("status")
    }

    @Test
    fun theStatusPageOfAComputerThatDoesNotAnswerSaysTheAgentIsUnknown() {
        showStatus(ConnectionStatus(ConnectionStatusKind.Unreachable, endpoint = "192.168.1.20:4510"))
        compose.onNodeWithText("Construct agent").assertIsDisplayed()
        compose.onNodeWithText("Unknown").assertIsDisplayed()
        compose.onNodeWithText("Known again when the computer answers.").assertIsDisplayed()
        compose.onNodeWithText("Try again").assertIsDisplayed()
        shot("status-unreachable")
    }

    private companion object {
        const val CAPTURE_TRIES = 5
        const val CAPTURE_PAUSE_MS = 1_000L
    }
}
