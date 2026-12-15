import Combine
import ConstructShared
import SwiftUI

/// Shows `MemoryScreen` with the state of the shell's `MemoryModel`: the shell keeps the model, so the Memory tab can
/// count what is overdue while another page is shown.
struct MemoryPage: View {
    @ObservedObject var model: MemoryModel
    let openSettings: () -> Void
    let ask: (String) -> Void

    var body: some View {
        MemoryScreen(state: model.state, actions: model.actions(openSettings: openSettings, ask: ask))
            .onAppear(perform: model.refresh)
    }
}

/// What the person can do on the page, so that the screen needs no state holder.
struct MemoryActions {
    let refresh: () -> Void
    /// A kind to list alone, or nil for every kind.
    let chooseKind: (String?) -> Void
    let search: (String) -> Void
    let open: (String) -> Void
    /// Keeps that many pages open and closes the ones above, as the navigation stack does going back; 0 is the list.
    let backTo: (Int) -> Void
    /// Settings, where the person chooses which tools Construct reads.
    let openSettings: () -> Void
    /// A new chat about the thing of that name.
    let ask: (String) -> Void
}

/// Owns the holder and the scope its reads run in, and closes the scope with the shell. It publishes the count of
/// what is overdue on its own, so the shell redraws for that count and not for every change of the page.
@MainActor
final class MemoryModel: ObservableObject {
    let state: FlowState<MemoryState>
    @Published private(set) var overdue = 0
    private let holder: MemoryHolder
    private let scope = UiScope()
    private var counting: AnyCancellable?

    init(construct: Construct, copy: CopyStore) {
        holder = MemoryHolder(construct: construct, scope: scope, record: { copy.syncRecord() })
        state = FlowState(holder.state)
        counting = state.$value
            .map { Int($0.overdue) }
            .removeDuplicates()
            .sink { [weak self] in self?.overdue = $0 }
    }

    func actions(openSettings: @escaping () -> Void, ask: @escaping (String) -> Void) -> MemoryActions {
        MemoryActions(
            refresh: holder.refresh,
            chooseKind: holder.chooseKind,
            search: holder.search,
            open: holder.openThing,
            backTo: { [holder] in holder.backTo(depth: Int32($0)) },
            openSettings: openSettings,
            ask: ask
        )
    }

    func refresh() {
        holder.refresh()
    }

    deinit {
        scope.close()
    }
}

extension View {
    /// Pushes the open page at `level` of `state` over this view while there is one. Going back past it, with the
    /// bar's button, a swipe or the button's menu, keeps the pages under it open and closes the rest.
    func thingPage(at level: Int, of state: MemoryState, actions: MemoryActions) -> some View {
        navigationDestination(isPresented: Binding(
            get: { state.pages.count > level },
            set: { if !$0 { actions.backTo(level) } }
        )) {
            ThingStackPage(level: level, state: state, actions: actions)
        }
    }
}

/// One page of the navigation stack: the open page at `level`, with the next one pushed over it. It keeps the page it
/// last drew, so the page still shows while it slides away after the holder has closed it. Its title is never drawn
/// (the hero names the thing), but the page above takes it for its back button: the kind of this thing, as the design
/// words Back.
private struct ThingStackPage: View {
    let level: Int
    let state: MemoryState
    let actions: MemoryActions
    @State private var kept: ThingPage?

    private var open: ThingPage? { level < state.pages.count ? state.pages[level] : nil }

    var body: some View {
        Group {
            if let page = open ?? kept {
                ThingPageScreen(page: page, open: actions.open, ask: actions.ask)
                    .navigationTitle(ThingPageText.back(PageBelow(kind: page.kind, space: page.space)))
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.visible, for: .navigationBar)
        .toolbar {
            ToolbarItem(placement: .principal) { Color.clear.frame(width: 1, height: 1) }
        }
        .onAppear { kept = open ?? kept }
        .onChange(of: open?.id) { _ in kept = open ?? kept }
        .thingPage(at: level + 1, of: state, actions: actions)
    }
}
