import Combine
import ConstructShared
import SwiftUI

/// What the chat page does for its screens: the chat itself, the history one step below it and the composer.
struct ChatActions {
    let newChat: () -> Void
    let open: (ConversationSummary) -> Void
    let openHistory: () -> Void
    let closeHistory: () -> Void
    let refresh: () -> Void
    let draft: () -> String
    let edit: (String) -> Void
    let send: (String) -> Void
    let stop: () -> Void
    let retry: () -> Void
    let delete: (String) -> Void
    /// A new chat with a question about a thing begun in the composer.
    let ask: (String) -> Void
}

/// A chat another page asks for: one about the thing it names. Each ask is new, so the same thing can be asked about
/// twice.
struct ChatAsk: Equatable {
    let id = UUID()
    let about: String
}

/// The chat page. The app may put one more thing on it: a button in the bar over a chat, and a page one step below the
/// chat that the button opens. The chat knows nothing of what they are; the app says when the page is open.
struct ChatPage<BarExtra: View, PageExtra: View>: View {
    @StateObject private var model: ChatPageModel
    let active: Bool
    let openSettings: () -> Void
    @Binding var pageExtraOpen: Bool
    let barExtra: BarExtra
    let pageExtra: PageExtra
    let ask: ChatAsk?
    let asked: () -> Void

    init(
        construct: Construct,
        settings: ModelSettingsStore,
        settingsChanges: AnyPublisher<Void, Never>,
        active: Bool,
        onActed: @escaping () -> Void,
        openSettings: @escaping () -> Void,
        pageExtraOpen: Binding<Bool>,
        @ViewBuilder barExtra: () -> BarExtra,
        @ViewBuilder pageExtra: () -> PageExtra,
        ask: ChatAsk?,
        asked: @escaping () -> Void
    ) {
        _model = StateObject(wrappedValue: ChatPageModel(
            construct: construct, settings: settings, settingsChanges: settingsChanges, onActed: onActed
        ))
        self.active = active
        self.openSettings = openSettings
        _pageExtraOpen = pageExtraOpen
        self.barExtra = barExtra()
        self.pageExtra = pageExtra()
        self.ask = ask
        self.asked = asked
    }

    var body: some View {
        ChatNavigation(
            state: model.state,
            actions: model.actions,
            active: active,
            openSettings: openSettings,
            pageExtraOpen: $pageExtraOpen,
            barExtra: barExtra,
            pageExtra: pageExtra,
            ask: ask,
            asked: asked
        )
    }
}

private struct ChatNavigation<BarExtra: View, PageExtra: View>: View {
    @ObservedObject var state: FlowState<ChatState>
    let actions: ChatActions
    let active: Bool
    let openSettings: () -> Void
    @Binding var pageExtraOpen: Bool
    let barExtra: BarExtra
    let pageExtra: PageExtra
    let ask: ChatAsk?
    let asked: () -> Void

    var body: some View {
        ChatThreadScreen(
            state: state.value,
            thread: state.value.thread,
            actions: actions,
            openSettings: openSettings,
            barExtra: barExtra
        )
        .navigationDestination(isPresented: Binding(
            get: { state.value.historyOpen },
            set: { if !$0 { actions.closeHistory() } }
        )) {
            ChatHistoryScreen(state: state.value, actions: actions)
        }
        .navigationDestination(isPresented: $pageExtraOpen) { pageExtra }
        .onChange(of: active) { if $0 { actions.refresh() } }
        // An ask made before the page was first drawn is applied when it appears, a later one when it comes.
        .onAppear(perform: applyAsk)
        .onChange(of: ask?.id) { _ in applyAsk() }
    }

    /// Starts the chat the pending ask is for, on the chat itself rather than the history or the extra page, and marks
    /// it done.
    private func applyAsk() {
        guard let ask else { return }
        actions.closeHistory()
        pageExtraOpen = false
        actions.ask(ask.about)
        asked()
    }
}

@MainActor
private final class ChatPageModel: ObservableObject {
    let state: FlowState<ChatState>
    private let holder: ChatHolder
    private let scope = UiScope()
    private var settingsObserver: AnyCancellable?

    init(
        construct: Construct,
        settings: ModelSettingsStore,
        settingsChanges: AnyPublisher<Void, Never>,
        onActed: @escaping () -> Void
    ) {
        holder = ChatHolder(
            construct: construct,
            settings: settings,
            scope: scope,
            storageDispatcher: BackgroundKt.backgroundDispatcher()
        )
        holder.onActed = onActed
        // The shared holder folds stream events into this state, including text and tool lines.
        state = FlowState(holder.state)
        settingsObserver = settingsChanges.sink { [holder] in holder.refreshModel() }
    }

    var actions: ChatActions {
        ChatActions(
            newChat: { [holder] in holder.doNewChat() },
            open: { [holder] in holder.open(summary: $0) },
            openHistory: { [holder] in holder.openHistory() },
            closeHistory: { [holder] in holder.closeHistory() },
            refresh: { [holder] in holder.refresh() },
            draft: { [holder] in holder.state.value.draft },
            edit: { [holder] in holder.changeDraft(text: $0) },
            send: { [holder] in holder.send(text: $0) },
            stop: { [holder] in holder.stop() },
            retry: { [holder] in holder.retry() },
            delete: { [holder] in holder.delete(which: $0) },
            ask: { [holder] in holder.ask(about: $0) }
        )
    }

    deinit {
        scope.close()
    }
}
