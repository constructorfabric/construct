import ConstructShared
import SwiftUI

/// The page of one thing as the design draws it, read-only: a hero, then a card for its summary, its latest
/// decisions, its next actions, promises and follow-ups (done ones crossed out), its metrics and questions, the people
/// who work on it, the things related to it and where it was learned. A linked thing calls `open`; `back` goes back.
/// It shows the page it is given and reads nothing itself. The design's Ask Construct, its menu and Forget are not
/// here: the phone only reads the facts.
struct ThingPageScreen: View {
    let page: ThingPage
    let open: (String) -> Void
    let back: () -> Void

    var body: some View {
        VStack(spacing: ConstructTheme.Space.none) {
            SyncNoticeRow()
            backBar
            // Each page has a scroll of its own: a page opened from another starts at its top.
            ScrollView {
                LazyVStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                    ThingHero(page: page)
                    summary
                    tracked
                    decisions
                    commitments(title: "Next actions", glyph: "checklist", items: page.actions)
                    commitments(title: "Promises", glyph: "hand.raised", items: page.promises)
                    commitments(title: "Follow-ups", glyph: "arrowshape.turn.up.left", items: page.followUps)
                    metrics
                    questions
                    ThingPeople(page: page, open: open)
                }
                .padding(ConstructTheme.Space.large)
            }
            .id(page.id)
            .accessibilityIdentifier("thing-page")
        }
        .background(ConstructTheme.color(.background))
    }

    private var backBar: some View {
        HStack {
            Button(action: back) {
                HStack(spacing: ConstructTheme.Space.extraSmall) {
                    Image(systemName: "chevron.left")
                        .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
                    Text(ThingPageText.back)
                        .font(.system(size: ConstructTheme.TextSize.body))
                }
                .foregroundColor(ConstructTheme.color(.linkForeground))
                .frame(minHeight: ConstructTheme.ControlSize.touch)
                .contentShape(Rectangle())
            }
            .accessibilityIdentifier("thing-back")
            Spacer()
        }
        .padding(.horizontal, ConstructTheme.Space.large)
    }

    @ViewBuilder private var summary: some View {
        if !page.summary.isEmpty || !page.rows.isEmpty {
            TitledCard(title: "Summary", glyph: "doc", divided: false) {
                if !page.summary.isEmpty {
                    Text(page.summary)
                        .font(.system(size: ConstructTheme.TextSize.body))
                        .foregroundColor(ConstructTheme.color(.foreground))
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, ConstructTheme.Space.large)
                        .padding(.bottom, ConstructTheme.Space.medium)
                }
                if !page.rows.isEmpty {
                    RowDivider(inset: ConstructTheme.Space.none)
                    ThingKeyValues(rows: page.rows)
                }
            }
        }
    }

    /// What the Time tracker counted: its tasks, then the things it links to, each with its time.
    @ViewBuilder private var tracked: some View {
        if let tracked = page.tracked {
            if tracked.trackerOnly { SectionNote(TrackedText.trackerOnlyNote) }
            if !tracked.tasks.isEmpty {
                TitledCard(title: TrackedText.tasksTitle, glyph: "clock", divided: false) {
                    FoldedRows(items: tracked.tasks) { task in
                        DesignRow(
                            title: task.name,
                            sub: TrackedText.details(task),
                            lead: { EmptyView() },
                            trail: { EmptyView() }
                        )
                    }
                }
            }
            ForEach(tracked.linked, id: \.kind) { group in
                TitledCard(title: TrackedText.linkedTitle(group.kind), glyph: "link", divided: false) {
                    FoldedRows(items: group.links) { link in linkedRow(link) }
                }
            }
        }
    }

    @ViewBuilder private func linkedRow(_ link: TrackedLink) -> some View {
        let row = DesignRow(
            title: link.name,
            lead: { EmptyView() },
            trail: {
                TrailText(TrackedText.time(link.minutes))
                if link.id != nil { RowChevron() }
            }
        )
        if let id = link.id {
            Button { open(id) } label: { row }
                .buttonStyle(.plain)
                .accessibilityIdentifier("thing-link")
        } else {
            row
        }
    }

    @ViewBuilder private var decisions: some View {
        if !page.decisions.isEmpty {
            TitledCard(title: "Latest decisions", glyph: "checkmark.circle", divided: false) {
                ForEach(Array(page.decisions.enumerated()), id: \.element.id) { index, decision in
                    if index > 0 { RowDivider(inset: ConstructTheme.Space.none) }
                    ThingEntryRow(
                        text: decision.text,
                        meta: [.text(ThingPageText.day(decision.date, todayYear: Int(page.todayYear)))]
                    )
                }
            }
        }
    }

    @ViewBuilder private func commitments(title: String, glyph: String, items: [PageCommitment]) -> some View {
        if !items.isEmpty {
            ThingCommitmentCard(title: title, glyph: glyph, items: items, todayYear: Int(page.todayYear))
        }
    }

    @ViewBuilder private var metrics: some View {
        if !page.metrics.isEmpty {
            VStack(alignment: .leading, spacing: ConstructTheme.Space.medium) {
                SectionLabel("Metrics")
                let columns = [
                    GridItem(.flexible(), spacing: ConstructTheme.Space.medium, alignment: .top),
                    GridItem(.flexible(), alignment: .top)
                ]
                LazyVGrid(columns: columns, spacing: ConstructTheme.Space.medium) {
                    ForEach(page.metrics, id: \.id) { ThingMetricCard(metric: $0) }
                }
            }
        }
    }

    @ViewBuilder private var questions: some View {
        if !page.questions.isEmpty {
            TitledCard(title: "Open questions", glyph: "questionmark.circle", divided: false) {
                ForEach(Array(page.questions.enumerated()), id: \.element.id) { index, question in
                    if index > 0 { RowDivider(inset: ConstructTheme.Space.none) }
                    ThingEntryRow(
                        text: question.text,
                        done: !question.answer.isEmpty,
                        extra: question.answer.isEmpty ? nil : "Answered: \(question.answer)",
                        meta: [.text("asked \(ThingPageText.day(question.askedAt, todayYear: Int(page.todayYear)))")]
                    )
                }
            }
        }
    }
}

/// The first rows of a list of what the Time tracker counted, and a row that shows the others, as the computer's page
/// does.
private struct FoldedRows<Item, Row: View>: View {
    let items: [Item]
    @ViewBuilder let row: (Item) -> Row
    @State private var all = false

    var body: some View {
        let hidden = items.count - Int(TrackedPartKt.TRACKED_SHOWN)
        let shown = all || hidden <= 0 ? items : Array(items.prefix(Int(TrackedPartKt.TRACKED_SHOWN)))
        ForEach(Array(shown.enumerated()), id: \.offset) { index, item in
            if index > 0 { RowDivider(inset: ConstructTheme.Space.none) }
            row(item)
        }
        if hidden > 0 { ThingFoldButton(hidden: hidden, all: all) { all.toggle() } }
    }
}

/// A card of the next actions, the promises or the follow-ups: the open ones first, then the latest done ones, and the
/// rest behind "Show full history".
private struct ThingCommitmentCard: View {
    let title: String
    let glyph: String
    let items: [PageCommitment]
    let todayYear: Int
    @State private var all = false

    var body: some View {
        let shown = ThingPageText.shown(items, all: all)
        let hidden = items.count - shown.count
        TitledCard(title: title, glyph: glyph, divided: false) {
            ForEach(Array(shown.enumerated()), id: \.element.id) { index, item in
                if index > 0 { RowDivider(inset: ConstructTheme.Space.none) }
                ThingEntryRow(text: item.text, done: item.done, meta: meta(of: item))
            }
            if hidden > 0 || all { ThingFoldButton(hidden: hidden, all: all) { all.toggle() } }
        }
    }

    /// The due mark: red when overdue, yellow when due soon, outlined otherwise and when done.
    private func meta(of item: PageCommitment) -> [ThingMeta] {
        guard let mark = ThingPageText.mark(item, todayYear: todayYear) else { return [] }
        let tone: DesignTone = switch (item.done, item.tone) {
        case (true, _): .outline
        case (_, .overdue): .danger
        case (_, .soon): .warning
        default: .outline
        }
        return [.badge(mark, tone)]
    }
}

/// The lead, the name, the status and when the thing last changed, then what is overdue or soon.
private struct ThingHero: View {
    let page: ThingPage

    var body: some View {
        HStack(spacing: ConstructTheme.Space.medium) {
            ThingLead(kind: page.kind, name: page.name, large: true)
            VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
                Text(page.name)
                    .font(.system(size: ConstructTheme.TextSize.heading, weight: .bold))
                    .foregroundColor(ConstructTheme.color(.foreground))
                    .accessibilityAddTraits(.isHeader)
                HStack(spacing: ConstructTheme.Space.small) {
                    if !page.status.isEmpty {
                        DesignBadge(text: page.status, tone: MemoryCard.tone(page.status), dot: true, compact: true)
                    }
                    if let changed = page.changed { quiet(MemoryText.ago(changed)) }
                }
                if let tracked = page.tracked { quiet("Time tracker: \(TrackedText.weeks(tracked.weeks))") }
                if let counts = ThingPageText.dueCounts(overdue: Int(page.overdue), dueSoon: Int(page.dueSoon)) {
                    Text(counts)
                        .font(.system(size: ConstructTheme.TextSize.secondary))
                        .foregroundColor(ConstructTheme.color(.destructive))
                }
            }
            Spacer(minLength: ConstructTheme.Space.none)
        }
        .accessibilityElement(children: .contain)
    }

    private func quiet(_ text: String) -> some View {
        Text(text)
            .font(.system(size: ConstructTheme.TextSize.secondary))
            .foregroundColor(ConstructTheme.color(.mutedForeground))
    }
}
