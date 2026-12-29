import ConstructShared
import SwiftUI

/// The card of one suggestion: what it is and who it is from, where it was seen and the words it was made from, what
/// Construct knows about the work, and what Construct can do, with the buttons that do it. A suggestion in progress
/// says that Construct is working on it and lists the steps of the run; a done one shows what the run ended with. A
/// part the suggestion does not have is left off, and a card the computer had to shorten says so at the top. A failed
/// read shows its reason above the card.
struct SuggestionCardScreen: View {
    let card: SuggestionCard
    /// What the run of a card in progress has done so far.
    let steps: StepsState
    let failure: String?
    let actions: SuggestionsActions

    var body: some View {
        VStack(spacing: ConstructTheme.Space.none) {
            SyncNoticeRow()
            SuggestionsFailureRow(failure: failure, tryAgain: actions.refresh)
            ScrollViewReader { scroll in
                ScrollView {
                    VStack(alignment: .leading, spacing: ConstructTheme.Space.medium) {
                        head
                        if card.cut { DesignAlert(text: SuggestionLabelsKt.CUT_NOTE, tone: .warning) }
                        if card.note == .working { SuggestionSteps(steps: steps) }
                        if !card.summary.isEmpty { paragraph(card.summary) }
                        timeLines
                        Text(card.where)
                            .font(.system(size: ConstructTheme.TextSize.secondary))
                            .foregroundColor(ConstructTheme.color(.mutedForeground))
                        if !card.quote.isEmpty { quote }
                        if !card.linked.isEmpty { linked }
                        known
                        if !card.problem.isEmpty {
                            Text(card.problem)
                                .font(.system(size: ConstructTheme.TextSize.secondary))
                                .foregroundColor(ConstructTheme.color(.mutedForeground))
                        }
                        if card.note != .none && card.note != .working {
                            DesignBadge(
                                text: SuggestionTextKt.noteText(note: card.note), tone: card.note.tone, dot: true
                            )
                        }
                        answer
                        skills
                        options
                        SuggestionButtons(card: card, actions: actions, scroll: scroll)
                    }
                    .padding(ConstructTheme.Space.large)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .scrollDismissesKeyboard(.interactively)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .syncNoticeLabel()
        .background(ConstructTheme.color(.background))
    }

    private var head: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
            Text(card.title)
                .font(.system(size: ConstructTheme.TextSize.heading, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.foreground))
                .accessibilityAddTraits(.isHeader)
                // On the title and not on the page: an id on a container can hide the ids of the buttons inside it.
                .accessibilityIdentifier("suggestion-card")
            Text(card.byline)
                .font(.system(size: ConstructTheme.TextSize.body))
                .foregroundColor(ConstructTheme.color(.mutedForeground))
        }
    }

    private func paragraph(_ text: String) -> some View {
        Text(text)
            .font(.system(size: ConstructTheme.TextSize.body))
            .foregroundColor(ConstructTheme.color(.foreground))
    }

    /// The lines Log my time would add, or those no report says are in the tracker.
    @ViewBuilder private var timeLines: some View {
        if !card.timeLines.isEmpty {
            VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
                Text(card.timeNote)
                    .font(.system(size: ConstructTheme.TextSize.secondary))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                ForEach(Array(card.timeLines.enumerated()), id: \.offset) { _, line in paragraph(line) }
            }
        }
    }

    /// The words the suggestion was made from, set apart from what is said about them.
    private var quote: some View {
        DesignCard {
            Text(card.quote)
                .font(.system(size: ConstructTheme.TextSize.body))
                .italic()
                .foregroundColor(ConstructTheme.color(.mutedForeground))
                .padding(ConstructTheme.Space.large)
        }
    }

    private var linked: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
            Text("Linked to")
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .foregroundColor(ConstructTheme.color(.mutedForeground))
            paragraph(card.linked.joined(separator: ", "))
        }
    }

    @ViewBuilder private var known: some View {
        if !card.known.isEmpty {
            section("What Construct knows about the work") {
                ForEach(Array(card.known.enumerated()), id: \.offset) { index, item in
                    if index > 0 { RowDivider() }
                    plainRow(title: item.name, sub: item.kind)
                }
            }
        }
    }

    @ViewBuilder private var answer: some View {
        if !card.answer.isEmpty {
            section("Construct’s final message") {
                Text(card.answer)
                    .font(.system(size: ConstructTheme.TextSize.body))
                    .foregroundColor(ConstructTheme.color(.foreground))
                    .padding(ConstructTheme.Space.large)
            }
        }
    }

    @ViewBuilder private var skills: some View {
        if !card.skills.isEmpty {
            section("Skills the run used") {
                ForEach(Array(card.skills.enumerated()), id: \.offset) { index, skill in
                    if index > 0 { RowDivider() }
                    plainRow(title: skill, sub: nil)
                }
            }
        }
    }

    /// What Construct can do about a new suggestion: the name of each option and what it does.
    @ViewBuilder private var options: some View {
        if !card.options.isEmpty {
            section("What Construct can do") {
                ForEach(Array(card.options.enumerated()), id: \.element.id) { index, option in
                    if index > 0 { RowDivider() }
                    plainRow(title: option.label, sub: option.does.isEmpty ? nil : option.does, subLines: 4)
                }
            }
        }
    }

    private func section<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
            SectionLabel(title)
            DesignCard { content() }
        }
    }

    private func plainRow(title: String, sub: String?, subLines: Int? = nil) -> some View {
        DesignRow(title: title, sub: sub, subLines: subLines, lead: { EmptyView() }, trail: { EmptyView() })
    }
}
