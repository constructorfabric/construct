import Combine
import ConstructShared
import SwiftUI

/// Shows `MemoryScreen` with the state of the shell's `MemoryModel`: the shell keeps the model, so the Memory tab can
/// count what is overdue while another page is shown.
struct MemoryPage: View {
    @ObservedObject var model: MemoryModel
    /// Whether the Memory tab is the one shown: choosing it reads Memory again. The holder reads when it starts, and
    /// closing a thing's page over the list does not read again.
    let active: Bool
    let openSettings: () -> Void
    let ask: (String) -> Void

    var body: some View {
        MemoryScreen(state: model.state, actions: model.actions(openSettings: openSettings, ask: ask))
            .onChange(of: active) { if $0 { model.refresh() } }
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

    /// `record` reads the copy's sync record: the computer's zone and whether it has sent a Time tracker.
    init(construct: Construct, record: @escaping () -> SyncRecord) {
        holder = MemoryHolder(construct: construct, scope: scope, record: record)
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
    /// menu, keeps the pages under the one left open and closes the rest. Only the holder opens a page. The path
    /// changes at once, before the holder's next state comes, so the stack never reads back the page it closed.
    var navigation: Binding<[ThingRoute]> {
        Binding(
            get: { self.path },
            set: { [weak self] kept in
                guard let self, kept.count < self.path.count else { return }
                self.path = Array(self.path.prefix(kept.count))
                self.holder.backTo(depth: Int32(kept.count))
            }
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
    @State private var menu = false
    /// Whether Ask Construct was chosen in the menu: the chat opens once the menu is away.
    @State private var asking = false

    private var open: ThingPage? {
        guard route.level < state.pages.count else { return nil }
        let page = state.pages[route.level]
        return page.id == route.id ? page : nil
    }

    var body: some View {
        Group {
            if let page = open ?? kept {
                ThingPageScreen(
                    page: page, open: actions.open, ask: actions.ask, openSettings: actions.openSettings
                )
                    .sheet(isPresented: $menu, onDismiss: { ask(page) }, content: {
                        ThingMenu(name: page.name) {
                            asking = true
                            menu = false
                        }
                    })
                    .navigationTitle(ThingPageText.back(PageBelow(kind: page.kind, space: page.space)))
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.visible, for: .navigationBar)
        .toolbar {
            ToolbarItem(placement: .principal) { Color.clear.frame(width: 1, height: 1) }
            ToolbarItem(placement: .navigationBarTrailing) {
                Button { menu = true } label: { FeatureIcon("MemoryMore", size: MemorySize.moreIcon) }
                    .tint(ConstructTheme.design(.primaryText))
                    .accessibilityLabel(ThingPageText.more)
                    .accessibilityIdentifier("thing-more")
            }
        }
        .onAppear { kept = open ?? kept }
        .onChange(of: open?.id) { _ in kept = open ?? kept }
    }

    private func ask(_ page: ThingPage) {
        guard asking else { return }
        asking = false
        actions.ask(page.name)
    }
}
