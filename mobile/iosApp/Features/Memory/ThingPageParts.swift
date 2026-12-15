import ConstructShared
import SwiftUI

// The parts of a thing's page, as the design draws them and as Android draws them.

/// The round avatar of a person, or the tile of another kind of thing, in the colour of its name: the same thing has
/// the same colour on every page.
struct ThingLead: View {
    let kind: String
    let mark: ThingMark
    var small = false

    private var size: CGFloat {
        small ? ConstructTheme.ControlSize.thingLeadSmall : ConstructTheme.ControlSize.thingLead
    }
    private var color: Color { ConstructTheme.slice(Int(mark.shade)) }

    var body: some View {
        Group {
            if kind == "person" {
                Text(mark.initials)
                    .font(.system(
                        size: small ? ConstructTheme.TextSize.caption : ConstructTheme.TextSize.secondary,
                        weight: .semibold
                    ))
                    .foregroundColor(Color.white)
                    .frame(width: size, height: size)
                    .background(color, in: Circle())
            } else {
                Image(systemName: ThingPageText.kindSymbol(kind))
                    .font(.system(size: size / 2, weight: .semibold))
                    .foregroundColor(color)
                    .frame(width: size, height: size)
                    .background(
                        color.opacity(ConstructTheme.Loading.soft),
                        in: RoundedRectangle(cornerRadius: ConstructTheme.Radius.small)
                    )
            }
        }
        .accessibilityHidden(true)
    }
}

/// A card of a thing's page: a head with a quiet symbol, a title and an optional action at its end, then its rows.
struct ThingCard<Content: View, Action: View>: View {
    let title: String
    let symbol: String
    @ViewBuilder let action: Action
    @ViewBuilder let content: Content

    var body: some View {
        DesignCard {
            HStack(spacing: ConstructTheme.Space.medium) {
                Image(systemName: symbol)
                    .font(.system(size: ConstructTheme.ControlSize.cardIcon))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                    .accessibilityHidden(true)
                Text(title)
                    .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
                    .foregroundColor(ConstructTheme.color(.foreground))
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: ConstructTheme.Space.small)
                action
            }
            .padding(.horizontal, ConstructTheme.Space.large)
            .padding(.top, ConstructTheme.Space.medium)
            .padding(.bottom, ConstructTheme.Space.small)
            content
        }
    }
}

extension ThingCard where Action == EmptyView {
    init(title: String, symbol: String, @ViewBuilder content: () -> Content) {
        self.init(title: title, symbol: symbol, action: { EmptyView() }, content: content)
    }
}

/// One entry of a card: a check when done, the main text (crossed out when done), an optional line under it and a
/// quiet line of meta parts that wraps.
struct ThingEntry<Meta: View>: View {
    let main: String
    var done = false
    var extra: String?
    @ViewBuilder let meta: Meta

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: ConstructTheme.Space.medium) {
            if done {
                Image(systemName: "checkmark.circle.fill")
                    .font(.system(size: ConstructTheme.ControlSize.cardIcon))
                    .foregroundColor(ConstructTheme.color(.success))
                    .accessibilityLabel("Done")
            }
            VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
                Text(main)
                    .font(.system(size: ConstructTheme.TextSize.body))
                    .strikethrough(done)
                    .foregroundColor(ConstructTheme.color(done ? .mutedForeground : .foreground))
                    .fixedSize(horizontal: false, vertical: true)
                if let extra {
                    Text(extra)
                        .font(.system(size: ConstructTheme.TextSize.secondary))
                        .foregroundColor(ConstructTheme.color(.foreground))
                        .fixedSize(horizontal: false, vertical: true)
                }
                meta
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, ConstructTheme.Space.large)
        .padding(.vertical, ConstructTheme.Space.medium)
        .accessibilityElement(children: .combine)
    }
}

/// A quiet word of an entry's meta line.
struct MetaText: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(text)
            .font(.system(size: ConstructTheme.TextSize.caption))
            .foregroundColor(ConstructTheme.color(.mutedForeground))
    }
}

/// The due mark of an item as a badge: red when overdue, yellow when due soon, outlined otherwise and when done.
struct DueBadge: View {
    let text: String
    let tone: DueTone?
    let done: Bool

    static func tone(_ tone: DueTone?, done: Bool) -> DesignTone {
        if done { return .outline }
        switch tone {
        case .overdue: return .danger
        case .soon: return .warning
        default: return .outline
        }
    }

    var body: some View {
        DesignBadge(text: text, tone: Self.tone(tone, done: done), compact: true)
    }
}

/// The lines of a card that tell a name and a value, as `.kv` of the design: the name on the leading side, the value
/// on the trailing side.
struct KeyValues: View {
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
                .padding(.vertical, ConstructTheme.Card.stack)
                .accessibilityElement(children: .combine)
            }
        }
        .padding(.horizontal, ConstructTheme.Space.large)
    }
}

/// One metric on a card of its own: its label, its value and its note.
struct MetricTile: View {
    let metric: PageMetric

    var body: some View {
        DesignCard {
            VStack(alignment: .leading, spacing: ConstructTheme.ControlSize.rowGap) {
                MetaText(metric.label)
                Text(metric.value)
                    .font(.system(size: ConstructTheme.TextSize.heading, weight: .bold))
                    .foregroundColor(ConstructTheme.color(.foreground))
                if !metric.note.isEmpty { MetaText(metric.note) }
            }
            .padding(.horizontal, ConstructTheme.Card.padding)
            .padding(.vertical, ConstructTheme.Space.medium)
            // A tile fills the height of its row, so the two of a row are as tall as each other.
            .frame(maxHeight: .infinity, alignment: .topLeading)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("thing-metric")
    }
}

/// The items of a card of open items: the open ones up to four and the latest done ones up to two, then a row that
/// shows the rest, as the computer's page does.
struct FoldedEntries: View {
    let items: [PageCommitment]
    let todayYear: Int
    @State private var full = false

    var body: some View {
        let shown = ThingPageText.shown(items, all: full)
        let hidden = items.count - shown.count
        ForEach(Array(shown.enumerated()), id: \.element.id) { index, item in
            if index > 0 { RowDivider() }
            ThingEntry(main: item.text, done: item.done) {
                if let mark = ThingPageText.mark(item, todayYear: todayYear) {
                    DueBadge(text: mark, tone: item.tone, done: item.done)
                }
            }
        }
        if hidden > 0 || full {
            RowDivider()
            Button(full ? TrackedText.showLess : TrackedText.showMore(hidden)) { full.toggle() }
                .font(.system(size: ConstructTheme.TextSize.body))
                .foregroundColor(ConstructTheme.color(.linkForeground))
                .frame(maxWidth: .infinity, minHeight: ConstructTheme.ControlSize.touch, alignment: .leading)
                .padding(.horizontal, ConstructTheme.Space.large)
        }
    }
}

/// The tonal small button of a thing's hero that asks Construct about the thing.
struct AskButton: View {
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Label(ThingPageText.ask, systemImage: "sparkles")
                .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
                .foregroundColor(ConstructTheme.design(.primaryText))
                .padding(.horizontal, ConstructTheme.Space.medium)
                .frame(minHeight: ConstructTheme.ControlSize.composerButton)
                .background(ConstructTheme.design(.primarySoft), in: Capsule())
        }
        .buttonStyle(.plain)
        .frame(minHeight: ConstructTheme.ControlSize.touch)
        .accessibilityIdentifier("thing-ask")
    }
}
