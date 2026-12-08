import ConstructShared
import SwiftUI

/// The page of one thing, read-only, as the design draws it: a hero with Ask Construct, its summary and details, what
/// the Time tracker counted, the latest decisions, the next actions, promises and follow-ups with due marks (done ones
/// crossed out), metrics, questions, the people who work on it, related things and where it was learned. A linked
/// thing calls `open`; `back` goes back to `below`; Ask Construct calls `ask` with the name of the thing. It shows the
/// page it is given and reads nothing itself.
struct ThingPageScreen: View {
    let page: ThingPage
    let below: PageBelow?
    let open: (String) -> Void
    let back: () -> Void
    let ask: (String) -> Void

    private var todayYear: Int { Int(page.todayYear) }

    var body: some View {
        VStack(spacing: ConstructTheme.Space.none) {
            SyncNoticeRow()
            backBar
            // Each page has a scroll of its own: a page opened from another starts at its top.
            ScrollView {
                LazyVStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                    hero
                    summary
                    tracked
                    decisions
                    commitments(title: "Next actions", symbol: "checklist", items: page.actions)
                    commitments(title: "Promises", symbol: "hand.raised", items: page.promises)
                    commitments(title: "Follow-ups", symbol: "arrowshape.turn.up.left", items: page.followUps)
                    metrics
                    questions
                    working
                    related
                    learnedFrom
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
                Label(ThingPageText.back(below), systemImage: "chevron.left")
                    .font(.system(size: ConstructTheme.TextSize.body))
                    .foregroundColor(ConstructTheme.color(.linkForeground))
                    .frame(minHeight: ConstructTheme.ControlSize.touch)
            }
            .accessibilityIdentifier("thing-back")
            Spacer()
        }
        .padding(.horizontal, ConstructTheme.Space.large)
    }

    /// The lead, the name, the status and when the thing last changed, what the Time tracker counted, and Ask
    /// Construct.
    private var hero: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.medium) {
            HStack(alignment: .center, spacing: ConstructTheme.Space.medium) {
                ThingLead(kind: page.kind, mark: page.mark)
                VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
                    Text(page.name)
                        .font(.system(size: ConstructTheme.TextSize.greeting, weight: .bold))
                        .foregroundColor(ConstructTheme.color(.foreground))
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityAddTraits(.isHeader)
                    HStack(spacing: ConstructTheme.Space.small) {
                        if !page.status.isEmpty {
                            let tone = MemoryCard.tone(page.status)
                            DesignBadge(text: page.status, tone: tone, dot: tone != .neutral, compact: true)
                        }
                        if let changed = page.changed { MetaText(MemoryText.ago(changed)) }
                    }
                    if let tracked = page.tracked { MetaText("Time tracker: \(TrackedText.weeks(tracked.weeks))") }
                }
            }
            AskButton { ask(page.name) }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder private var summary: some View {
        if !page.summary.isEmpty || !page.rows.isEmpty {
            ThingCard(title: "Summary", symbol: "note.text") {
                if !page.summary.isEmpty {
                    Text(page.summary)
                        .font(.system(size: ConstructTheme.TextSize.body))
                        .foregroundColor(ConstructTheme.color(.foreground))
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.horizontal, ConstructTheme.Space.large)
                        .padding(.bottom, ConstructTheme.Space.medium)
                }
                if !page.rows.isEmpty {
                    RowDivider(inset: ConstructTheme.Space.none)
                    KeyValues(rows: page.rows)
                }
            }
        }
    }

    /// What the Time tracker counted: its tasks, then the things it links to, each with its time.
    @ViewBuilder private var tracked: some View {
        if let tracked = page.tracked {
            if tracked.trackerOnly { MetaText(TrackedText.trackerOnlyNote) }
            if !tracked.tasks.isEmpty {
                ThingCard(title: TrackedText.tasksTitle, symbol: "clock") {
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
                ThingCard(title: TrackedText.linkedTitle(group.kind), symbol: "clock") {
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
            ThingCard(title: "Latest decisions", symbol: "checkmark.circle") {
                ForEach(Array(page.decisions.enumerated()), id: \.element.id) { index, decision in
                    if index > 0 { RowDivider() }
                    ThingEntry(main: decision.text) { MetaText(ThingPageText.day(decision.date, todayYear: todayYear)) }
                }
            }
        }
    }

    @ViewBuilder private func commitments(title: String, symbol: String, items: [PageCommitment]) -> some View {
        if !items.isEmpty {
            ThingCard(title: title, symbol: symbol) {
                FoldedEntries(items: items, todayYear: todayYear)
            }
        }
    }

    /// The metrics, two to a row under a label of their own.
    @ViewBuilder private var metrics: some View {
        if !page.metrics.isEmpty {
            SectionLabel(ThingPageText.metrics)
            LazyVGrid(
                columns: Array(repeating: GridItem(.flexible(), spacing: ConstructTheme.Space.medium), count: 2),
                spacing: ConstructTheme.Space.medium
            ) {
                ForEach(page.metrics, id: \.id) { MetricTile(metric: $0) }
            }
        }
    }

    /// The questions: an answered one is done, with its answer under it.
    @ViewBuilder private var questions: some View {
        if !page.questions.isEmpty {
            ThingCard(title: "Open questions", symbol: "questionmark.circle") {
                ForEach(Array(page.questions.enumerated()), id: \.element.id) { index, question in
                    if index > 0 { RowDivider() }
                    ThingEntry(
                        main: question.text,
                        done: !question.answer.isEmpty,
                        extra: question.answer.isEmpty ? nil : ThingPageText.answered(question.answer)
                    ) { MetaText(ThingPageText.asked(question.askedAt, todayYear: todayYear)) }
                }
            }
        }
    }

    @ViewBuilder private var working: some View {
        if !page.working.isEmpty {
            ThingCard(title: "Who is working on what", symbol: "person.2") {
                DesignBadge(text: ThingPageText.now, tone: .success, dot: true, compact: true)
            } content: {
                // A person can work on a thing through more than one link, so the rows are keyed by position.
                ForEach(Array(page.working.enumerated()), id: \.offset) { index, person in
                    if index > 0 { RowDivider() }
                    Button { open(person.id) } label: {
                        DesignRow(title: person.name, sub: person.what, titleInk: .linkForeground) {
                            ThingLead(kind: "person", mark: person.mark, small: true)
                        } trail: {
                            RowChevron()
                        }
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("thing-link")
                }
            }
        }
    }

    @ViewBuilder private var related: some View {
        if !page.related.isEmpty {
            ThingCard(title: "Related", symbol: "link") {
                ForEach(Array(page.related.enumerated()), id: \.element.id) { index, related in
                    if index > 0 { RowDivider() }
                    Button { open(related.id) } label: {
                        DesignRow(title: related.name, sub: related.line) {
                            ThingLead(kind: related.kind, mark: related.mark, small: true)
                        } trail: {
                            DesignBadge(text: ThingPageText.kind(related.kind, space: related.space), compact: true)
                            RowChevron()
                        }
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("thing-link")
                }
            }
        }
    }

    @ViewBuilder private var learnedFrom: some View {
        if !page.learnedFrom.isEmpty {
            ThingCard(title: "Learned from", symbol: "cylinder.split.1x2") {
                ForEach(Array(page.learnedFrom.enumerated()), id: \.offset) { index, learned in
                    if index > 0 { RowDivider() }
                    DesignRow(title: learned.tool) {
                        ToolMark(tool: learned.tool, size: ConstructTheme.ControlSize.toolLead)
                    } trail: {
                        TrailText(ThingPageText.learnedCount(learned.count))
                    }
                }
            }
        }
    }
}

/// The first rows of a list of what the Time tracker counted, and a row that shows the others, as the computer's
/// page does.
private struct FoldedRows<Item, Row: View>: View {
    let items: [Item]
    @ViewBuilder let row: (Item) -> Row
    @State private var all = false

    var body: some View {
        let hidden = items.count - Int(TrackedPartKt.TRACKED_SHOWN)
        let shown = all || hidden <= 0 ? items : Array(items.prefix(Int(TrackedPartKt.TRACKED_SHOWN)))
        ForEach(Array(shown.enumerated()), id: \.offset) { index, item in
            if index > 0 { RowDivider() }
            row(item)
        }
        if hidden > 0 {
            RowDivider()
            Button(all ? TrackedText.showLess : TrackedText.showMore(hidden)) { all.toggle() }
                .font(.system(size: ConstructTheme.TextSize.body))
                .foregroundColor(ConstructTheme.color(.linkForeground))
                .frame(maxWidth: .infinity, minHeight: ConstructTheme.ControlSize.touch, alignment: .leading)
                .padding(.horizontal, ConstructTheme.Space.large)
        }
    }
}
