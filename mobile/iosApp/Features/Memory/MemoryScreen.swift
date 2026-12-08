import ConstructShared
import SwiftUI

/// The Memory screen: Work and Personal, a search, the chips of the kinds with their counts and the things as cards, a
/// section for each kind. It shows the state it is given and loads nothing itself.
struct MemoryScreen: View {
    @ObservedObject var state: FlowState<MemoryState>
    let actions: MemoryActions

    var body: some View {
        MemoryContent(state: state.value, actions: actions)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ConstructTheme.color(.background))
    }
}

/// Draws one `MemoryState`. A failed read shows its reason above what is on screen; the computer being off and the
/// time of the last sync are told by the notice that is the first row of the page.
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
        /// A thing the person opened: its page takes the place of the list.
        case thing(ThingPage)
    }

    static func layout(for state: MemoryState) -> Layout {
        if let page = state.page {
            return .thing(page)
        } else if state.loading && state.facts.isEmpty && state.failure == nil {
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
        case .thing(let thing): ThingPageScreen(page: thing, open: actions.open, back: actions.back)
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
                    spaces
                    if state.tabs.isEmpty {
                        empty(title: nil, text: MemoryText.emptySpace(state.space))
                    } else {
                        MemorySearchField(
                            placeholder: MemoryText.searchHint(total: Int(state.total)),
                            heldText: state.search,
                            search: actions.search
                        )
                        kinds
                        results
                        SectionNote(MemoryText.learnsFrom)
                            .padding(.horizontal, ConstructTheme.Space.large)
                    }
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

    private var spaces: some View {
        DesignSegmented(
            options: [(MemorySpace.work, MemoryText.space(.work)), (MemorySpace.personal, MemoryText.space(.personal))],
            selection: Binding(get: { state.space }, set: actions.chooseSpace)
        )
        .padding(.horizontal, ConstructTheme.Space.large)
        .accessibilityIdentifier("memory-space")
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
                            title: MemoryText.tab(tab.kind, space: state.space),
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
        MemoryText.sectionLabel(section.kind, space: state.space, count: section.rows.count)
    }

    private func empty(title: String?, text: String) -> some View {
        VStack(spacing: ConstructTheme.Space.small) {
            if let title {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: ConstructTheme.ControlSize.iconLarge - ConstructTheme.Space.small))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                    .accessibilityHidden(true)
                Text(title)
                    .font(.system(size: ConstructTheme.TextSize.lead, weight: .semibold))
                    .foregroundColor(ConstructTheme.color(.foreground))
            }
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
/// or an input method never sees the text rewritten by the holder's state a tick later. The holder clears the search
/// when the space changes, and the box follows that.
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
