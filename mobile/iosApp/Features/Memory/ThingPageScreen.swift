import ConstructShared
import SwiftUI

/// The page of one thing, read-only, as the design draws it: a hero with Ask Construct, its summary and details, what
/// the Time tracker counted, the latest decisions, the next actions, promises and follow-ups with due marks (done ones
/// crossed out), metrics, questions, the people who work on it, related things and where it was learned. A linked
/// thing calls `open`; Ask Construct calls `ask` with the name of the thing. The way back and the menu are the
/// navigation bar's. It shows the page it is given and reads nothing itself.
struct ThingPageScreen: View {
    let page: ThingPage
    let open: (String) -> Void
    let ask: (String) -> Void
    let openSettings: () -> Void

    private var todayYear: Int { Int(page.todayYear) }

    var body: some View {
        VStack(spacing: ConstructTheme.Space.none) {
            SyncNoticeRow()
            // Each page has a scroll of its own: a page opened from another starts at its top.
            ScrollView {
                LazyVStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                    hero
                    summary
                    tracked
                    decisions
                    commitments(title: "Next actions", icon: "MemoryListChecks", items: page.actions)
                    commitments(title: "Promises", icon: "MemoryHandshake", items: page.promises)
                    commitments(title: "Follow-ups", icon: "MemoryReply", items: page.followUps)
                    metrics
                    questions
                    working
                    related
                    learnedFrom
                }
                .padding(.horizontal, ConstructTheme.Space.large)
                .padding(.top, ConstructTheme.Space.small)
                .padding(.bottom, ConstructTheme.Space.extraLarge)
            }
            .id(page.id)
            .accessibilityIdentifier("thing-page")
        }
        .syncNoticeLabel()
        .background(ConstructTheme.color(.background))
    }

    /// The lead, the name, the status and when the thing last changed, what the Time tracker counted, and Ask
    /// Construct.
    private var hero: some View {
        VStack(alignment: .leading, spacing: MemorySize.cards) {
            HStack(alignment: .center, spacing: ConstructTheme.Space.medium) {
                ThingLead(kind: page.kind, mark: page.mark)
                VStack(alignment: .leading, spacing: MemorySize.lines) {
                    Text(page.name)
                        .memoryText(.hero)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityAddTraits(.isHeader)
                    FlowLayout {
                        if !page.status.isEmpty { StatusBadge(status: page.status) }
                        if let changed = page.changed { MetaText(MemoryText.ago(changed)) }
                    }
                    if let tracked = page.tracked { MetaText("Time tracker: \(TrackedText.weeks(tracked.weeks))") }
                }
            }
            AskButton { ask(page.name) }
        }
        .padding(.top, ConstructTheme.Space.extraSmall)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder private var summary: some View {
        if !page.summary.isEmpty || !page.rows.isEmpty {
            ThingCard(title: "Summary", icon: "MemoryNote") {
                if !page.summary.isEmpty {
                    Text(page.summary)
                        .memoryText(.text, .ink2)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.horizontal, ConstructTheme.Space.large)
                        .padding(.top, ConstructTheme.Space.extraSmall)
                        .padding(.bottom, ConstructTheme.Space.large)
                }
                if !page.rows.isEmpty {
                    if !page.summary.isEmpty {
                        Hairline(inset: ConstructTheme.Space.none).padding(.top, MemorySize.details)
                    }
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
                ThingCard(title: TrackedText.tasksTitle, icon: "MemoryClock") {
                    FoldedRows(items: tracked.tasks) { task in
                        ThingRow(
                            title: task.name,
                            sub: TrackedText.details(task),
                            lead: { EmptyView() },
                            trail: { EmptyView() }
                        )
                    }
                }
            }
            ForEach(tracked.linked, id: \.kind) { group in
                ThingCard(title: TrackedText.linkedTitle(group.kind), icon: ThingPageText.kindIcon(group.kind)) {
                    FoldedRows(items: group.links) { link in linkedRow(link) }
                }
            }
        }
    }

    @ViewBuilder private func linkedRow(_ link: TrackedLink) -> some View {
        let row = ThingRow(
            title: link.name,
            lead: { EmptyView() },
            trail: {
                RowEnd(TrackedText.time(link.minutes))
                if link.id != nil { FaintChevron() }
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
            ThingCard(title: "Latest decisions", icon: "MemoryCircleCheck") {
                FoldedEntries(items: page.decisions) { decision in
                    ThingEntry(
                        main: [LinkPart(text: decision.text)],
                        meta: ThingPageText.meta(decision, todayYear: todayYear),
                        open: open
                    )
                }
            }
        }
    }

    @ViewBuilder private func commitments(title: String, icon: String, items: [PageCommitment]) -> some View {
        if !items.isEmpty {
            ThingCard(title: title, icon: icon) {
                FoldedEntries(items: items, done: \.done) { item in
                    ThingEntry(
                        main: [LinkPart(text: item.text)],
                        meta: ThingPageText.meta(item, todayYear: todayYear),
                        done: item.done,
                        open: open
                    )
                }
            }
        }
    }

    /// The metrics, two to a row under a label of their own; the two of a row are as tall as the taller, as on the
    /// computer, and a last one alone keeps half the width.
    @ViewBuilder private var metrics: some View {
        if !page.metrics.isEmpty {
            let all = page.metrics
            let rows = stride(from: 0, to: all.count, by: 2).map { Array(all[$0..<min($0 + 2, all.count)]) }
            VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
                GroupLabel(ThingPageText.metrics)
                Grid(horizontalSpacing: MemorySize.cards, verticalSpacing: MemorySize.cards) {
                    ForEach(rows, id: \.first?.id) { row in
                        GridRow {
                            ForEach(row, id: \.id) { MetricTile(metric: $0) }
                            if row.count == 1 { Color.clear.gridCellUnsizedAxes(.vertical) }
                        }
                    }
                }
            }
            .padding(.top, ConstructTheme.Space.extraSmall)
        }
    }

    /// The questions, the open ones first: an answered one is done, with its answer under it.
    @ViewBuilder private var questions: some View {
        if !page.questions.isEmpty {
            ThingCard(title: "Open questions", icon: "MemoryHelp") {
                FoldedEntries(items: page.questions, done: { !$0.answer.isEmpty }, entry: { question in
                    ThingEntry(
                        main: [LinkPart(text: question.text)],
                        meta: ThingPageText.meta(question, todayYear: todayYear),
                        done: !question.answer.isEmpty,
                        extra: question.answer.isEmpty ? nil : ThingPageText.answered(question.answer),
                        open: open
                    )
                })
            }
        }
    }

    @ViewBuilder private var working: some View {
        if !page.working.isEmpty {
            ThingCard(title: "Who is working on what", icon: "MemoryUsers") {
                MemoryBadge(text: ThingPageText.now, tone: .success, dot: true)
            } content: {
                FoldedEntries(items: page.working) { person in
                    ThingEntry(
                        main: ThingPageText.work(person),
                        meta: ThingPageText.meta(person, todayYear: todayYear),
                        open: open
                    )
                }
            }
        }
    }

    @ViewBuilder private var related: some View {
        if !page.related.isEmpty {
            ThingCard(title: "Related", icon: "MemoryLink") {
                ForEach(Array(page.related.enumerated()), id: \.element.id) { index, related in
                    if index > 0 { Hairline(inset: MemorySize.relatedInset) }
                    Button { open(related.id) } label: {
                        ThingRow(
                            title: related.name,
                            kind: ThingPageText.kind(related.kind, space: related.space),
                            sub: related.line,
                            lead: { ThingLead(kind: related.kind, mark: related.mark, small: true) },
                            trail: { FaintChevron() }
                        )
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("thing-link")
                }
            }
        }
    }

    /// The tools it was read from, how often each, and where to choose what they may read.
    @ViewBuilder private var learnedFrom: some View {
        if !page.learnedFrom.isEmpty {
            ThingCard(title: "Learned from", icon: "MemoryDatabase") {
                ForEach(Array(page.learnedFrom.enumerated()), id: \.offset) { index, learned in
                    if index > 0 { Hairline(inset: MemorySize.toolInset) }
                    ThingRow(
                        title: learned.tool,
                        lead: { ToolMark(tool: learned.tool, size: ConstructTheme.ControlSize.toolLead) },
                        trail: { RowEnd(ThingPageText.learnedCount(learned.count)) }
                    )
                }
                SettingsNote(before: "What each tool may read is in ", link: "Settings", after: ".",
                             openSettings: openSettings)
                    .padding(.horizontal, ConstructTheme.Space.large)
                    .padding(.bottom, MemorySize.card)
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
            if index > 0 { Hairline() }
            row(item)
        }
        if hidden > 0 { MoreRow(full: all, hidden: hidden) { all.toggle() } }
    }
}
