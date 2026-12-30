import Combine
import ConstructShared
import SwiftUI

/// The shell: the frame and the page each tab shows. A page is a folder under `Features/`.
struct RootView: View {
    let composition: Composition
    @Environment(\.scenePhase) private var scenePhase
    @State private var selected = Page.chat
    /// A chat Memory asked for, until the Chat page has started it.
    @State private var ask: ChatAsk?
    @AppStorage(Appearance.storageKey) private var appearance = Appearance.system
    @StateObject private var connection: ConnectionModel
    @StateObject private var sync: SyncModel
    @StateObject private var glasshouse: GlasshouseModel
    @StateObject private var suggestions: SuggestionsModel
    @State private var suggestionsOpen = false
    /// The shell keeps the Memory page's model, so its tab counts what is overdue while another page is shown.
    @StateObject private var memory: MemoryModel

    init(composition: Composition) {
        self.composition = composition
        _connection = StateObject(wrappedValue: ConnectionModel(connection: composition.phoneConnection))
        _sync = StateObject(wrappedValue: SyncModel(syncer: composition.syncer, timing: composition.syncTiming))
        // The shell keeps the Glasshouse page, so its web view is not made again when another page is shown.
        _glasshouse = StateObject(wrappedValue: GlasshouseModel(
            startAddress: GlasshouseStartAddress.configured(),
            version: GlasshouseStartAddress.appVersion()
        ))
        // The shell keeps the Suggestions page, so the count on the lightbulb is there before the page is opened.
        _suggestions = StateObject(wrappedValue: SuggestionsModel(
            construct: composition.construct, reader: composition.stepsReader
        ))
        _memory = StateObject(wrappedValue: MemoryModel(
            construct: composition.construct,
            record: { [copy = composition.copy] in copy.syncRecord() }
        ))
        ConstructTheme.styleNavigationBar()
    }

    var body: some View {
        let copying = firstCopy
        frame
            .preferredColorScheme(appearance.colorScheme)
            .feedbackOnShake(page: selected) { SharedFeedbackSender(construct: composition.construct) }
            .accessibilityHidden(copying != nil)
            .overlay {
                // On top of the tabs, not instead of them: the page the person was on is still there when the copy
                // is done.
                if let copying {
                    FirstCopyScreen(state: copying)
                        .accessibilityAddTraits(.isModal)
                }
            }
            .onAppear {
                suggestions.onActed { [sync] in sync.holder.syncChange() }
                // The run of the open card has ended: a sync nobody waits for brings its final message now.
                suggestions.onNews { [sync] in sync.holder.checkNow() }
                suggestions.setOnScreen(suggestionsShown)
                // Either side can end the pairing, and the notice of the old computer goes then.
                sync.holder.follow(connection: connection.holder)
                setForeground(scenePhase == .active)
            }
            .onChange(of: scenePhase) { phase in setForeground(phase == .active) }
            .onChange(of: suggestionsShown) { suggestions.setOnScreen($0) }
            .onChange(of: sync.state.value.notice) { SyncAnnouncement.post($0) }
    }

    /// The first copy shows only for a phone that is paired and reaches its computer: a phone that is not paired has
    /// no copy to make, and a computer that does not answer is told by the notice, with the pages and the Computer
    /// page still open so the person can try again, pair again or unpair.
    private var firstCopy: FirstCopy? {
        guard connection.state.value.kind == .connected else { return nil }
        return sync.state.value.firstCopy.flatMap { $0.running ? $0 : nil }
    }

    /// Whether the Suggestions page is what the person sees now.
    private var suggestionsShown: Bool {
        scenePhase == .active && selected == .chat && suggestionsOpen
    }

    private func setForeground(_ active: Bool) {
        connection.holder.setForeground(active: active)
        sync.holder.setForeground(active: active)
    }

    /// Checks the computer again and copies from it: "Try again" on a notice and on the Computer page.
    private var tryAgain: () -> Void {
        { [connection, sync] in
            connection.holder.tryAgain()
            sync.holder.syncNow()
        }
    }

    private var frame: some View {
        AppFrame(
            syncNotice: SyncNoticeContent(
                notice: sync.state.value.notice,
                lastSynced: SyncText.date(sync.state.value.lastSyncedAt),
                tryAgain: tryAgain
            ),
            selected: $selected,
            badges: [.memory: memory.overdue],
            memoryPath: memory.navigation
        ) { page in
            switch page {
            case .chat:
                ChatPage(
                    construct: composition.construct,
                    settings: composition.modelSettings,
                    settingsChanges: composition.modelSettingsDidCommit.eraseToAnyPublisher(),
                    active: selected == .chat,
                    // A message, an answer or a deleted chat goes to the computer now, without a word on the page.
                    onActed: { [sync] in sync.holder.sendChange() },
                    openSettings: { selected = .settings },
                    pageExtraOpen: $suggestionsOpen,
                    barExtra: {
                        SuggestionsButton(state: suggestions.state) {
                            // Opening the page reads again, so it starts from what the copy holds now and not from
                            // an old failure.
                            suggestions.actions.refresh()
                            suggestionsOpen = true
                        }
                    },
                    pageExtra: {
                        SuggestionsPage(
                            state: suggestions.state, steps: suggestions.steps, actions: suggestions.actions
                        )
                    },
                    ask: ask,
                    asked: { ask = nil }
                )
            case .memory:
                MemoryPage(
                    model: memory,
                    active: selected == .memory,
                    openSettings: { selected = .settings },
                    ask: { name in
                        ask = ChatAsk(about: name)
                        selected = .chat
                    }
                )
            case .tracker:
                // The computer's Time tracker from the copy, as on Android.
                TimeTrackerPage(
                    construct: composition.construct,
                    record: composition.syncRecord,
                    lastSynced: sync.state.value.lastSyncedAt,
                    extras: DesignExtras.tracker
                )
            case .glasshouse: GlasshousePage(model: glasshouse)
            case .settings:
                SettingsPage(
                    settings: composition.modelSettings,
                    extras: DesignExtras.settings,
                    status: computerStatus(connection.state.value, sync.state.value),
                    onCommit: { composition.modelSettingsDidCommit.send(()) },
                    computer: {
                        ComputerPage(
                            status: Publishers.CombineLatest(connection.state.$value, sync.state.$value)
                                .map { computerStatus($0, $1) }
                                .eraseToAnyPublisher(),
                            connection: composition.phoneConnection,
                            copy: composition.copy,
                            activity: ComputerActivity.init(_:),
                            retry: tryAgain,
                            syncNow: sync.holder.syncNow,
                            afterPairing: sync.holder.syncNow
                        )
                    }
                )
            }
        }
    }
}

/// What the Computer page and the Settings row say about the connection and the copy.
private func computerStatus(_ connection: ConnectionStatus, _ sync: SyncState) -> ComputerStatus {
    #if DEBUG && targetEnvironment(simulator)
    // The Simulator's screenshot run has no computer, so its Settings and Status page show one that answers.
    if ProcessInfo.processInfo.arguments.contains("--design-shots") { return .designSample }
    #endif
    let kind = connection.kind
    let unreachable = kind == .unreachable || kind == .noNetwork
    let needsLocalNetwork = kind == .networkPermission
    return ComputerStatus(
        label: unreachable ? "Not reachable" : kind.title,
        notice: needsLocalNetwork
            ? ComputerStatus.allowLocalNetwork
            : kind.title + (kind.detail.map { ". \($0)" } ?? "."),
        endpoint: connection.endpoint,
        lastSynced: SyncText.date(sync.lastSyncedAt),
        syncing: sync.notice == .syncing,
        checking: kind == .checking,
        unpaired: kind == .notPaired,
        connected: kind == .connected,
        canRetry: kind.canRetry,
        needsLocalNetwork: needsLocalNetwork,
        dot: kind.dot,
        badge: kind.badge,
        tone: kind.tone
    )
}

#if DEBUG && targetEnvironment(simulator)
extension ComputerStatus {
    /// A paired computer that answers, for the screenshots of the Settings list and the Status page.
    static let designSample = Self(
        label: ConnectionStatusKind.connected.title, notice: ConnectionStatusKind.connected.title + ".",
        endpoint: "192.168.1.20:4510", lastSynced: Date(), syncing: false, checking: false, unpaired: false,
        connected: true, canRetry: false, needsLocalNetwork: false, dot: ConnectionStatusKind.connected.dot,
        badge: ConnectionStatusKind.connected.badge, tone: ConnectionStatusKind.connected.tone
    )
}
#endif

extension ConnectionStatusKind {
    /// The dot of a state: green when connected, red when the computer cannot be reached, grey while the state is
    /// not known.
    var dot: ColorRole {
        switch self {
        case .connected: return .success
        case .checking, .notPaired: return .borderStrong
        default: return .destructive
        }
    }

    /// The tone of the badge of a state: green when the computer answers, red when it cannot be reached.
    var tone: DesignTone {
        switch self {
        case .connected: return .success
        case .checking, .notPaired: return .neutral
        case .networkPermission, .phoneUpdate, .computerUpdate: return .warning
        default: return .danger
        }
    }
}

extension ComputerActivity {
    /// The screen's reading of a pairing result, which `feature/status` words for both phones.
    init(_ result: PairResult) {
        let operation = result.toOperation()
        self.init(
            busy: operation.busy,
            paired: operation.paired,
            message: operation.message,
            needsNetworkPermission: operation.needsNetworkPermission,
            needsFreshCode: operation.needsFreshCode
        )
    }
}

@MainActor
final class ConnectionModel: ObservableObject {
    let holder: ConnectionHolder
    let state: FlowState<ConnectionStatus>
    private let scope = UiScope()
    private var forwarding: AnyCancellable?

    init(connection: PhoneConnection) {
        holder = ConnectionHolder(connection: connection, scope: scope)
        state = FlowState(holder.state)
        forwarding = state.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }
    }

    deinit {
        scope.close()
    }
}
