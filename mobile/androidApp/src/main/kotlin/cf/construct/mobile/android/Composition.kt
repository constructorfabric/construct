package cf.construct.mobile.android

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.os.Build
import cf.construct.mobile.core.chat.ChatCore
import cf.construct.mobile.core.chat.nativeChatCore
import cf.construct.mobile.core.connection.PhoneConnection
import cf.construct.mobile.core.connection.defaultPhoneConnection
import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.database.CopyStore
import cf.construct.mobile.core.database.PhoneConstruct
import cf.construct.mobile.core.database.androidCopyDriver
import cf.construct.mobile.core.keys.ModelSettingsStore
import cf.construct.mobile.core.keys.androidModelSettingsStore
import cf.construct.mobile.core.keys.androidPairingSecret
import cf.construct.mobile.core.sync.SyncEngine
import cf.construct.mobile.core.sync.Syncer
import kotlinx.coroutines.Dispatchers

/**
 * The one place the app's objects are built. To run the app on [cf.construct.mobile.core.construct.FakeConstruct]
 * instead of the phone's copy, change [createConstruct] and nothing else.
 */
internal fun createConstruct(
    store: CopyStore,
    modelSettings: ModelSettingsStore,
): Construct = PhoneConstruct(store, modelSettings, Dispatchers.IO)

internal fun createCopy(context: Context): CopyStore =
    CopyStore(androidCopyDriver(context)).also(::seedCopy).also { useExampleMemoryIfAsked(context, it) }

/** The provider setting encrypted under an Android Keystore key. */
internal fun createModelSettingsStore(context: Context): ModelSettingsStore = androidModelSettingsStore(context)

internal fun createChatCore(): ChatCore = nativeChatCore()

/**
 * [copy] decides, each time a pairing completes, whether what the phone holds of the computer stays: it stays for
 * the same computer and goes for another one. It goes too when the computer revokes the phone.
 */
internal fun createPhoneConnection(
    context: Context,
    pollIntervalMillis: Long,
    copy: CopyStore,
) = defaultPhoneConnection(
    androidPairingSecret(context),
    networkAvailable = { context.getSystemService(ConnectivityManager::class.java)?.activeNetwork != null },
    localAccess = { context.hasLocalNetworkPermission() },
    pollIntervalMillis = pollIntervalMillis,
    adoptComputer = copy::adoptComputer,
    removeComputerCopy = copy::removeComputerCopy,
)

/** The sync copies from the paired computer into [copy]. A debug build lets a test pace it (see [SyncTesting]). */
internal fun createSyncer(
    connection: PhoneConnection,
    copy: CopyStore,
): Syncer = SyncTesting.wrap(SyncEngine(connection, copy))

internal fun Context.hasLocalNetworkPermission() =
    Build.VERSION.SDK_INT < LOCAL_NETWORK_PERMISSION_API ||
        checkSelfPermission(Manifest.permission.ACCESS_LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED

private const val LOCAL_NETWORK_PERMISSION_API = 37
