import ConstructShared
import SwiftUI

/// Builds the holder of the Memory page and shows `MemoryScreen` with its state.
struct MemoryPage: View {
    @StateObject private var model: MemoryModel

    private let openSettings: () -> Void
    private let ask: (String) -> Void

    init(
        construct: Construct,
        copy: CopyStore,
        openSettings: @escaping () -> Void,
        ask: @escaping (String) -> Void
    ) {
        _model = StateObject(wrappedValue: MemoryModel(construct: construct, copy: copy))
        self.openSettings = openSettings
        self.ask = ask
    }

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

/// Owns the holder and the scope its reads run in, and closes the scope with the page.
@MainActor
final class MemoryModel: ObservableObject {
    let state: FlowState<MemoryState>
    private let holder: MemoryHolder
    private let scope = UiScope()

    init(construct: Construct, copy: CopyStore) {
        holder = MemoryHolder(construct: construct, scope: scope, record: { copy.syncRecord() })
        state = FlowState(holder.state)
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
