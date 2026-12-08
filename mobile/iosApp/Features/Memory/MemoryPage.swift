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
    let back: () -> Void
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
            back: holder.back,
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
