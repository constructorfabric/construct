import ConstructShared
import SwiftUI

/// The lead of a thing: the round mark of a person with their initials, the soft tile of another kind of thing. The
/// colour depends on the name alone, so the same thing has the same colour on every page.
struct ThingLead: View {
    let kind: String
    let name: String
    var large = false

    private var side: CGFloat {
        large ? ConstructTheme.ControlSize.tile + ConstructTheme.Space.extraSmall : ConstructTheme.ControlSize.tile
    }

    private var tint: Color {
        ConstructTheme.slice(Int(MemoryPeopleKt.shadeOf(name: name)))
    }

    var body: some View {
        Group {
            if kind == "person" {
                Text(MemoryPeopleKt.initials(name: name))
                    .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
                    .foregroundColor(Color.white)
                    .frame(width: side, height: side)
                    .background(tint, in: Circle())
            } else {
                Image(systemName: ThingPageText.symbol(kind))
                    .font(.system(size: ConstructTheme.ControlSize.smallIcon, weight: .semibold))
                    .foregroundColor(tint)
                    .frame(width: side, height: side)
                    .background(
                        tint.opacity(ConstructTheme.Loading.soft),
                        in: RoundedRectangle(cornerRadius: ConstructTheme.Radius.small)
                    )
            }
        }
        .accessibilityHidden(true)
    }
}

/// A part of the quiet line under an entry: a word, or a badge such as a due mark.
enum ThingMeta {
    case text(String)
    case badge(String, DesignTone)
}

/// An entry of a card: its text (crossed out, with a check before it, when done) and a quiet line under it.
struct ThingEntryRow: View {
    let text: String
    var done = false
    /// A line of its own under the text, such as the answer to a question.
    var extra: String?
    var meta: [ThingMeta] = []

    var body: some View {
        HStack(alignment: .top, spacing: ConstructTheme.Space.medium) {
            if done {
                Image(systemName: "checkmark.circle")
                    .font(.system(size: ConstructTheme.TextSize.lead))
                    .foregroundColor(ConstructTheme.design(.success))
                    .accessibilityHidden(true)
            }
            VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
                Text(text)
                    .font(.system(size: ConstructTheme.TextSize.body))
                    .strikethrough(done)
                    .foregroundColor(ConstructTheme.color(done ? .mutedForeground : .foreground))
                    .multilineTextAlignment(.leading)
                if let extra {
                    Text(extra)
                        .font(.system(size: ConstructTheme.TextSize.secondary))
                        .foregroundColor(ConstructTheme.color(.foreground))
                }
                if !meta.isEmpty {
                    HStack(spacing: ConstructTheme.Space.small) {
                        ForEach(Array(meta.enumerated()), id: \.offset) { _, part in
                            switch part {
                            case .text(let words):
                                Text(words)
                                    .font(.system(size: ConstructTheme.TextSize.secondary))
                                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                            case .badge(let words, let tone):
                                DesignBadge(text: words, tone: tone, compact: true)
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, ConstructTheme.Space.large)
        .padding(.vertical, ConstructTheme.Space.medium)
        .accessibilityElement(children: .combine)
    }
}

/// The lines of a card that tell a name and its value, such as the details of a thing.
struct ThingKeyValues: View {
    let rows: [PageRow]

    var body: some View {
        VStack(spacing: ConstructTheme.Space.none) {
            ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                if index > 0 { RowDivider(inset: ConstructTheme.Space.none) }
                HStack(alignment: .firstTextBaseline, spacing: ConstructTheme.Space.large) {
                    Text(row.label)
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                    Text(row.value)
                        .fontWeight(.medium)
                        .foregroundColor(ConstructTheme.color(.foreground))
                        .multilineTextAlignment(.trailing)
                        .frame(maxWidth: .infinity, alignment: .trailing)
                }
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .padding(.vertical, ConstructTheme.Space.medium)
                .accessibilityElement(children: .combine)
            }
        }
        .padding(.horizontal, ConstructTheme.Space.large)
    }
}

/// One metric: its label, its value and its note, on a card of its own.
struct ThingMetricCard: View {
    let metric: PageMetric

    var body: some View {
        DesignCard {
            VStack(alignment: .leading, spacing: ConstructTheme.ControlSize.rowGap) {
                Text(metric.label)
                    .font(.system(size: ConstructTheme.TextSize.caption))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                Text(metric.value)
                    .font(.system(size: ConstructTheme.TextSize.heading, weight: .bold))
                    .foregroundColor(ConstructTheme.color(.foreground))
                if !metric.note.isEmpty {
                    Text(metric.note)
                        .font(.system(size: ConstructTheme.TextSize.caption))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                }
            }
            .padding(.horizontal, ConstructTheme.Card.padding)
            .padding(.vertical, ConstructTheme.Space.medium)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
        }
    }
}

/// The row of a card that shows the entries the card holds back, or folds them again.
struct ThingFoldButton: View {
    let hidden: Int
    let all: Bool
    let toggle: () -> Void

    var body: some View {
        RowDivider(inset: ConstructTheme.Space.none)
        Button(action: toggle) {
            Text(all ? TrackedText.showLess : TrackedText.showMore(hidden))
                .font(.system(size: ConstructTheme.TextSize.body))
                .foregroundColor(ConstructTheme.color(.linkForeground))
                .frame(maxWidth: .infinity, minHeight: ConstructTheme.ControlSize.touch, alignment: .leading)
                .padding(.horizontal, ConstructTheme.Space.large)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("thing-more")
    }
}
