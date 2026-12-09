import ConstructShared
import SwiftUI

/// The Suggestions page: the three lists (New, In progress, Done) as chips with their counts, and the suggestions of
/// the chosen list as rows. It shows the state it is given and loads nothing itself; the card of one suggestion is
/// `SuggestionCardScreen`, one step below.
struct SuggestionsScreen: View {
    @ObservedObject var state: FlowState<SuggestionsState>
    let actions: SuggestionsActions

    var body: some View {
        SuggestionsContent(state: state.value, actions: actions)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ConstructTheme.color(.background))
    }
}

/// Draws one `SuggestionsState`. A failed read shows its reason above what is on screen; the computer being off and
/// the time of the last sync are told by the notice that is the first row of the page.
struct SuggestionsContent: View {
    let state: SuggestionsState
    let actions: SuggestionsActions

    /// What the page shows for a state: the choice the body makes, apart from the drawing.
    enum Layout: Equatable {
        case loading
        /// A first read that failed has nothing to show but its reason.
        case firstReadFailed
        case nothingSuggested
        case lists
    }

    static func layout(for state: SuggestionsState) -> Layout {
        if !state.read {
            return state.failure == nil ? .loading : .firstReadFailed
        }
        return state.total == 0 ? .nothingSuggested : .lists
    }

    /// The order of the chips.
    static let groups: [SuggestionGroup] = [.theNew, .inProgress, .done]

    var body: some View {
        switch Self.layout(for: state) {
        case .loading:
            SyncNoticePage { ProgressView() }
        case .firstReadFailed:
            SyncNoticePage { SuggestionsFailureRow(failure: state.failure, tryAgain: actions.refresh) }
        case .nothingSuggested:
            SyncNoticePage {
                VStack(spacing: ConstructTheme.Space.none) {
                    SuggestionsFailureRow(failure: state.failure, tryAgain: actions.refresh)
                    SuggestionsEmpty(title: SuggestionLabelsKt.NO_SUGGESTIONS_TITLE,
                                     text: SuggestionLabelsKt.NO_SUGGESTIONS_TEXT)
                }
            }
        case .lists:
            lists
        }
    }

    private var lists: some View {
        VStack(spacing: ConstructTheme.Space.none) {
            SyncNoticeRow()
            SuggestionsFailureRow(failure: state.failure, tryAgain: actions.refresh)
            ScrollView {
                VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                    groups
                    if state.rows.isEmpty {
                        SuggestionsEmpty(title: nil, text: SuggestionLabelsKt.emptyText(group: state.group))
                    } else {
                        rows
                    }
                }
                .padding(.vertical, ConstructTheme.Space.small)
            }
            .refreshable { actions.refresh() }
        }
    }

    /// The three lists as chips, each with how many suggestions it holds.
    private var groups: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: ConstructTheme.Space.small) {
                ForEach(Self.groups, id: \.self) { group in
                    DesignChip(
                        title: SuggestionLabelsKt.groupLabel(group: group),
                        count: count(of: group),
                        selected: state.group == group
                    ) { actions.showGroup(group) }
                }
            }
            .padding(.horizontal, ConstructTheme.Space.large)
        }
        .accessibilityIdentifier("suggestions-groups")
    }

    private var rows: some View {
        DesignCard {
            ForEach(Array(state.rows.enumerated()), id: \.element.id) { index, row in
                if index > 0 { RowDivider() }
                SuggestionRowButton(row: row, open: actions.open)
            }
        }
        .padding(.horizontal, ConstructTheme.Space.large)
        .accessibilityIdentifier("suggestions-rows")
    }

    private func count(of group: SuggestionGroup) -> Int {
        switch group {
        case .theNew: Int(state.newCount)
        case .inProgress: Int(state.inProgressCount)
        case .done: Int(state.doneCount)
        }
    }
}

/// The reason a read failed, with the button that reads again. It is the same row above the lists and above a card.
struct SuggestionsFailureRow: View {
    let failure: String?
    let tryAgain: () -> Void

    var body: some View {
        if let failure {
            HStack {
                Text(failure)
                    .font(.system(size: ConstructTheme.TextSize.secondary))
                    .foregroundColor(ConstructTheme.color(.destructive))
                    .frame(maxWidth: .infinity, alignment: .leading)
                Button("Try again", action: tryAgain)
                    .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
                    .foregroundColor(ConstructTheme.color(.linkForeground))
                    .frame(minHeight: ConstructTheme.ControlSize.touch)
                    .accessibilityIdentifier("suggestions-try-again")
            }
            .padding(.horizontal, ConstructTheme.Space.large)
            .accessibilityIdentifier("suggestions-failure")
        }
    }
}

/// One suggestion of a list: its title, what its run is doing and where it was seen, and a note when its run needs a
/// look. Pressing it opens the card.
private struct SuggestionRowButton: View {
    let row: SuggestionRow
    let open: (String) -> Void

    /// How many lines the second line of a row may take: what the run is doing, and where it was seen.
    private static let subLines = 3

    var body: some View {
        Button { open(row.id) } label: {
            DesignRow(
                title: row.title,
                sub: [row.latest, row.where].filter { !$0.isEmpty }.joined(separator: "\n"),
                subLines: Self.subLines,
                lead: { EmptyView() },
                trail: {
                    if row.note != .none {
                        DesignBadge(text: SuggestionTextKt.noteText(note: row.note), tone: row.note.tone, dot: true)
                    }
                    RowChevron()
                }
            )
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("suggestion-row-\(row.id)")
    }
}

extension RowNote {
    /// A run in progress is information, a run that did not log it all is a warning.
    var tone: DesignTone { self == .working ? .info : .warning }
}

/// What a page says when it has nothing to list: a title when no list has anything, and a line of text.
struct SuggestionsEmpty: View {
    let title: String?
    let text: String

    var body: some View {
        VStack(spacing: ConstructTheme.Space.small) {
            if let title {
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
        .accessibilityIdentifier("suggestions-message")
    }
}
