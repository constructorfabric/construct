import ConstructShared
import SwiftUI

/// The Memory screen: a search, the chips of the kinds of Work and Personal with their counts and the things as cards,
/// a section for each kind. It shows the state it is given and loads nothing itself.
struct MemoryScreen: View {
    @ObservedObject var state: FlowState<MemoryState>
    let actions: MemoryActions

    var body: some View {
        MemoryContent(state: state.value, actions: actions)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ConstructTheme.color(.background))
            // A thing the person opens is pushed over the list, and each one it links to over it, so each page slides
            // in from the side and goes back with the bar's button or a swipe. The shell gives the tab's stack the
            // path of the open pages.
            .navigationDestination(for: ThingRoute.self) { route in
                ThingStackPage(route: route, state: state.value, actions: actions)
            }
    }
}

/// Draws the list of one `MemoryState`; the pages of things are pushed over it. A failed read shows its reason above
/// what is on screen; the computer being off and the time of the last sync are told by the notice that is the first
/// row of the page.
struct MemoryContent: View {
    let state: MemoryState
    let actions: MemoryActions

    /// What the page shows for a state: the choice the body makes, apart from the drawing.
    enum Layout: Equatable {
        case loading
        /// A first read that failed has nothing to show but its reason.
        case firstReadFailed
        case nothingLearned
        case page
    }

    static func layout(for state: MemoryState) -> Layout {
        if state.loading && state.facts.isEmpty && state.failure == nil {
            return .loading
        } else if state.failure != nil && state.facts.isEmpty {
            return .firstReadFailed
        } else if state.nothingLearned {
            return .nothingLearned
        }
        return .page
    }

    var body: some View {
        switch Self.layout(for: state) {
        case .loading: SyncNoticePage { ProgressView() }
        case .firstReadFailed: SyncNoticePage { failure }
        case .nothingLearned: SyncNoticePage { message(MemoryText.nothingLearned) }
        case .page: page
        }
    }

    private var page: some View {
        VStack(spacing: ConstructTheme.Space.none) {
            SyncNoticeRow()
            if state.failure != nil {
                failure
            }
            ScrollView {
                VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                    MemorySearchField(
                        placeholder: MemoryText.searchHint(total: Int(state.total)),
                        heldText: state.search,
                        search: actions.search
                    )
                    kinds
                    results
                    learnsFrom
                }
                .padding(.vertical, ConstructTheme.Space.small)
            }
        }
    }

    private var failure: some View {
        HStack {
            Text(state.failure ?? "")
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .foregroundColor(ConstructTheme.color(.destructive))
                .frame(maxWidth: .infinity, alignment: .leading)
            Button(MemoryText.tryAgain, action: actions.refresh)
                .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.linkForeground))
                .frame(minHeight: ConstructTheme.ControlSize.touch)
                .accessibilityIdentifier("memory-try-again")
        }
        .padding(.horizontal, ConstructTheme.Space.large)
        .accessibilityIdentifier("memory-failure")
    }

    /// Where what the page lists comes from, and the way to Settings to choose it.
    private var learnsFrom: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.none) {
            SectionNote(MemoryText.learnsFrom)
            Button(MemoryText.chooseWhatItReads, action: actions.openSettings)
                .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.linkForeground))
                .padding(.horizontal, ConstructTheme.Space.extraSmall)
                .frame(minHeight: ConstructTheme.ControlSize.touch)
                .accessibilityIdentifier("memory-choose-what-it-reads")
        }
        .padding(.horizontal, ConstructTheme.Space.large)
    }

    /// The chips: All, then one for each kind with how many things it has. The chip of the kind shown alone gives All.
    private var kinds: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: ConstructTheme.Space.small) {
                    DesignChip(title: MemoryText.all, selected: state.kind == nil) { actions.chooseKind(nil) }
                        .id(Self.allChip)
                    ForEach(state.tabs, id: \.kind) { tab in
                        DesignChip(
                            title: MemoryText.tab(tab.kind),
                            count: Int(tab.count),
                            selected: tab.kind == state.kind
                        ) { actions.chooseKind(tab.kind == state.kind ? nil : tab.kind) }
                        .id(tab.kind)
                    }
                }
                .padding(.horizontal, ConstructTheme.Space.large)
            }
            .onChange(of: state.kind) { proxy.scrollTo($0 ?? Self.allChip, anchor: .center) }
        }
        .accessibilityIdentifier("memory-tabs")
    }

    private static let allChip = "memory-all-kinds"

    @ViewBuilder private var results: some View {
        if state.sections.isEmpty {
            empty(title: MemoryText.nothingFound, text: MemoryText.nothingFoundText(state.search))
        } else {
            LazyVStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                ForEach(state.sections, id: \.kind) { section in
                    VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
                        SectionLabel(label(of: section))
                        VStack(spacing: ConstructTheme.Card.stack) {
                            ForEach(section.rows, id: \.id) { MemoryCard(row: $0, open: actions.open) }
                        }
                    }
                }
            }
            .padding(.horizontal, ConstructTheme.Space.large)
            .accessibilityIdentifier("memory-rows")
        }
    }

    private func label(of section: MemorySection) -> String {
        MemoryText.sectionLabel(section.kind, count: section.rows.count)
    }

    private func empty(title: String, text: String) -> some View {
        VStack(spacing: ConstructTheme.Space.small) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: ConstructTheme.ControlSize.iconLarge - ConstructTheme.Space.small))
                .foregroundColor(ConstructTheme.color(.mutedForeground))
                .accessibilityHidden(true)
            Text(title)
                .font(.system(size: ConstructTheme.TextSize.lead, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.foreground))
            Text(text)
                .font(.system(size: ConstructTheme.TextSize.body))
                .foregroundColor(ConstructTheme.color(.mutedForeground))
                .multilineTextAlignment(.center)
        }
        .padding(.horizontal, ConstructTheme.Space.extraLarge)
        .padding(.vertical, ConstructTheme.Space.extraExtraLarge)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("memory-message")
    }

    private func message(_ text: String) -> some View {
        Text(text)
            .font(.system(size: ConstructTheme.TextSize.body))
            .foregroundColor(ConstructTheme.color(.mutedForeground))
            .multilineTextAlignment(.center)
            .padding(ConstructTheme.Space.extraLarge)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .accessibilityIdentifier("memory-message")
    }
}

/// The search box. It keeps the text it shows in its own state and passes each change to the holder, so a fast typist
/// or an input method never sees the text rewritten by the holder's state a tick later. When the holder clears the
/// search, the box follows that.
private struct MemorySearchField: View {
    let placeholder: String
    let heldText: String
    let search: (String) -> Void
    @State private var text = ""

    var body: some View {
        HStack(spacing: ConstructTheme.Space.small) {
            Image(systemName: "magnifyingglass")
                .foregroundColor(ConstructTheme.color(.mutedForeground))
                .accessibilityHidden(true)
            TextField(placeholder, text: $text)
                .font(.system(size: ConstructTheme.TextSize.body))
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.search)
                .accessibilityIdentifier("memory-search")
        }
        .padding(.horizontal, ConstructTheme.Space.medium)
        .frame(height: ConstructTheme.ControlSize.search)
        .background(
            ConstructTheme.color(.secondary),
            in: RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium)
        )
        .padding(.horizontal, ConstructTheme.Space.large)
        .onAppear { text = heldText }
        .onChange(of: text) { if $0 != heldText { search($0) } }
        .onChange(of: heldText) { if $0 != text && $0.isEmpty { text = "" } }
    }
}
