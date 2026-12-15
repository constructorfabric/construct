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
    /// The open pages as the Memory tab's navigation stack holds them, the list being under the first.
    @Published private(set) var path: [ThingRoute] = []
    private let holder: MemoryHolder
    private let scope = UiScope()
    private var counting: AnyCancellable?
    private var routing: AnyCancellable?

    init(construct: Construct, copy: CopyStore) {
        holder = MemoryHolder(construct: construct, scope: scope, record: { copy.syncRecord() })
        state = FlowState(holder.state)
        counting = state.$value
            .map { Int($0.overdue) }
            .removeDuplicates()
            .sink { [weak self] in self?.overdue = $0 }
        routing = state.$value
            .map { $0.pages.enumerated().map { ThingRoute(id: $1.id, level: $0) } }
            .removeDuplicates()
            .sink { [weak self] in self?.path = $0 }
    }

    func actions(openSettings: @escaping () -> Void, ask: @escaping (String) -> Void) -> MemoryActions {
        MemoryActions(
            refresh: holder.refresh,
            chooseKind: holder.chooseKind,
            search: holder.search,
            open: holder.openThing,
            openSettings: openSettings,
            ask: ask
        )
    }

    func refresh() {
        holder.refresh()
    }

    /// The path the navigation stack reads and changes: going back, with the bar's button, a swipe or the button's
    /// menu, keeps the pages under the one left open and closes the rest. Only the holder opens a page.
    var navigation: Binding<[ThingRoute]> {
        Binding(
            get: { self.path },
            set: { [holder] in holder.backTo(depth: Int32($0.count)) }
        )
    }

    deinit {
        scope.close()
    }
}

/// One page on the Memory tab's navigation stack: the thing opened `level` pages over the list.
struct ThingRoute: Hashable {
    let id: String
    let level: Int
}

/// The page of one route on the navigation stack. It keeps the page it last drew, so the page still shows while it
/// slides away after the holder has closed it. Its title is never drawn (the hero names the thing), but the page above
/// takes it for its back button: the kind of this thing, as the design words Back.
struct ThingStackPage: View {
    let route: ThingRoute
    let state: MemoryState
    let actions: MemoryActions
    @State private var kept: ThingPage?

    private var open: ThingPage? {
        guard route.level < state.pages.count else { return nil }
        let page = state.pages[route.level]
        return page.id == route.id ? page : nil
    }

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
    }
}
