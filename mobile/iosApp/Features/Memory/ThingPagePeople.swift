import ConstructShared
import SwiftUI

/// The last cards of a thing's page: the people who work on it, the things related to it and the tools that taught the
/// profile about it. A person or a thing that has a page calls `open`.
struct ThingPeople: View {
    let page: ThingPage
    let open: (String) -> Void

    var body: some View {
        working
        related
        learned
    }

    @ViewBuilder private var working: some View {
        if !page.working.isEmpty {
            TitledCard(title: "Who is working on what", glyph: "person.2", divided: false) {
                ForEach(Array(page.working.enumerated()), id: \.offset) { index, person in
                    if index > 0 { RowDivider(inset: ConstructTheme.Space.none) }
                    Button { open(person.id) } label: {
                        DesignRow(
                            title: person.name,
                            sub: person.what,
                            lead: { ThingLead(kind: "person", name: person.name) },
                            trail: { RowChevron() }
                        )
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("thing-link")
                }
            }
        }
    }

    @ViewBuilder private var related: some View {
        if !page.related.isEmpty {
            TitledCard(title: "Related", glyph: "link", divided: false) {
                ForEach(Array(page.related.enumerated()), id: \.element.id) { index, item in
                    if index > 0 { RowDivider(inset: ConstructTheme.Space.none) }
                    Button { open(item.id) } label: { ThingRelatedRow(item: item) }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("thing-link")
                }
            }
        }
    }

    @ViewBuilder private var learned: some View {
        if !page.learnedFrom.isEmpty {
            TitledCard(title: "Learned from", glyph: "book", divided: false) {
                ForEach(Array(page.learnedFrom.enumerated()), id: \.offset) { index, item in
                    if index > 0 { RowDivider(inset: ConstructTheme.Space.none) }
                    DesignRow(
                        title: item.tool,
                        lead: { EmptyView() },
                        trail: { TrailText(ThingPageText.learned(item)) }
                    )
                }
            }
        }
    }
}

/// A related thing: its lead, its name with its kind, what it is, and a chevron.
private struct ThingRelatedRow: View {
    let item: PageRelated

    var body: some View {
        HStack(spacing: ConstructTheme.Space.medium) {
            ThingLead(kind: item.kind, name: item.name)
            VStack(alignment: .leading, spacing: ConstructTheme.ControlSize.rowGap) {
                HStack(spacing: ConstructTheme.Space.small) {
                    Text(item.name)
                        .font(.system(size: ConstructTheme.TextSize.body))
                        .foregroundColor(ConstructTheme.color(.foreground))
                        .multilineTextAlignment(.leading)
                    DesignBadge(text: ThingPageText.kind(item.kind, space: item.space), tone: .neutral, compact: true)
                }
                if !item.line.isEmpty {
                    Text(item.line)
                        .font(.system(size: ConstructTheme.TextSize.caption))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                        .multilineTextAlignment(.leading)
                }
            }
            Spacer(minLength: ConstructTheme.Space.small)
            RowChevron()
        }
        .padding(.horizontal, ConstructTheme.Space.large)
        .padding(.vertical, ConstructTheme.Space.medium)
        .frame(minHeight: ConstructTheme.ControlSize.touch)
        .contentShape(Rectangle())
    }
}
