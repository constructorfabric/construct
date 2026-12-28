import ConstructShared
import SwiftUI

// The parts of a thing's page, as the design draws them and as Android draws them.

/// The round avatar of a person, or the tile of another kind of thing, in the colour of its name: the same thing has
/// the same colour on every page.
struct ThingLead: View {
    let kind: String
    let mark: ThingMark
    var small = false

    private var color: Color { ConstructTheme.slice(Int(mark.shade)) }

    var body: some View {
        Group {
            if kind == "person" { avatar } else { tile }
        }
        // The mark of a person is a little smaller than a small tile; the names beside them still line up.
        .frame(width: small ? ConstructTheme.ControlSize.thingLeadSmall : ConstructTheme.ControlSize.thingLead)
        .accessibilityHidden(true)
    }

    private var avatar: some View {
        let size = small ? ConstructTheme.ControlSize.person : ConstructTheme.ControlSize.thingLead
        let letters = small ? ConstructTheme.TextSize.mark : MemorySize.avatarText
        return Text(mark.initials)
            .font(.system(size: letters, weight: .semibold))
            .foregroundColor(Color.white)
            .frame(width: size, height: size)
            .background(color, in: Circle())
    }

    private var tile: some View {
        let size = small ? ConstructTheme.ControlSize.thingLeadSmall : ConstructTheme.ControlSize.thingLead
        let radius = small ? MemorySize.tileSmallRadius : MemorySize.tileRadius
        let icon = small ? MemorySize.tileSmallIcon : MemorySize.tileIcon
        return FeatureIcon(ThingPageText.kindIcon(kind), size: icon)
            .foregroundColor(color)
            .frame(width: size, height: size)
            .background(color.opacity(ConstructTheme.Loading.soft), in: RoundedRectangle(cornerRadius: radius))
    }
}

/// A card of a thing's page: a head with a quiet icon, a title and an optional action at its end, then its rows.
struct ThingCard<Content: View, Action: View>: View {
    let title: String
    let icon: String
    @ViewBuilder let action: Action
    @ViewBuilder let content: Content

    var body: some View {
        MemorySurface {
            HStack(spacing: ConstructTheme.Space.small) {
                FeatureIcon(icon, size: MemorySize.icon)
                    .foregroundColor(ConstructTheme.design(.quiet))
                Text(title)
                    .memoryText(.title)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityAddTraits(.isHeader)
                action
            }
            .padding(.horizontal, ConstructTheme.Space.large)
            .padding(.top, MemorySize.card)
            .padding(.bottom, ConstructTheme.Space.extraSmall)
            content
        }
    }
}

extension ThingCard where Action == EmptyView {
    init(title: String, icon: String, @ViewBuilder content: () -> Content) {
        self.init(title: title, icon: icon, action: { EmptyView() }, content: content)
    }
}

/// One entry of a card: a check when done, the main text (crossed out when done), a quiet line of `meta` parts with
/// dots between them, which wraps, and `extra` words under it.
struct ThingEntry: View {
    let main: [LinkPart]
    let meta: [EntryMeta]
    var done = false
    var extra: String?
    let open: (String) -> Void

    /// The names of the entry that open a page, for VoiceOver: it reads an entry as one, with an action for each.
    private var names: [LinkPart] {
        let quiet = meta.flatMap { part -> [LinkPart] in
            if case .words(let words) = part { return words }
            return []
        }
        return (main + quiet).filter { $0.opens != nil }
    }

    var body: some View {
        HStack(alignment: .top, spacing: ConstructTheme.Space.medium) {
            if done {
                FeatureIcon("MemoryCircleCheck", size: MemorySize.icon)
                    .foregroundColor(ConstructTheme.design(.success))
                    .padding(.top, MemorySize.badgeTop)
            }
            VStack(alignment: .leading, spacing: MemorySize.entry) {
                LinkText(parts: main, look: .text, ink: done ? .quiet : .ink, struck: done, open: open)
                if !meta.isEmpty {
                    FlowLayout {
                        ForEach(Array(meta.enumerated()), id: \.offset) { index, part in
                            // The dot goes with the part before it, so that no line begins with one.
                            HStack(spacing: ConstructTheme.Space.small) {
                                EntryMetaPart(part: part, open: open)
                                if index < meta.count - 1 { MetaText("·") }
                            }
                        }
                    }
                }
                if let extra {
                    Text(extra).memoryText(.meta, .ink2).fixedSize(horizontal: false, vertical: true)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, ConstructTheme.Space.large)
        .padding(.vertical, ConstructTheme.Space.medium)
        .accessibilityElement(children: .combine)
        .accessibilityValue(done ? "Done" : "")
        .accessibilityActions {
            ForEach(names, id: \.opens) { name in
                Button("Open \(name.text)") { name.opens.map(open) }
            }
        }
    }
}

/// One part of the quiet line of an entry.
private struct EntryMetaPart: View {
    let part: EntryMeta
    let open: (String) -> Void

    var body: some View {
        switch part {
        case .words(let words):
            LinkText(parts: words, look: .meta, ink: .quiet, open: open)
        case .due(let text, let tone):
            MemoryBadge(text: text, tone: tone)
        case .ticket(let id):
            Text(id).memoryText(.ticket, .primaryText)
        case .source(let source):
            HStack(spacing: MemorySize.parts) {
                if !source.tool.isEmpty {
                    ToolMark(tool: source.tool, size: ConstructTheme.ControlSize.toolMark)
                }
                Text(source.text).memoryText(.age, .quiet)
            }
        }
    }
}

/// A quiet word of a page.
struct MetaText: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(text).memoryText(.meta, .quiet)
    }
}

/// How the due mark of an item is drawn: red when overdue, yellow when due soon, outlined otherwise and when done.
enum DueBadge {
    static func tone(_ tone: DueTone?, done: Bool) -> DesignTone {
        if done { return .outline }
        switch tone {
        case .overdue: return .danger
        case .soon: return .warning
        default: return .outline
        }
    }
}

/// The lines of a card that tell a name and a value, as `.kv` of the design.
struct KeyValues: View {
    let rows: [PageRow]

    var body: some View {
        VStack(spacing: ConstructTheme.Space.none) {
            ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                if index > 0 { Hairline(inset: ConstructTheme.Space.none) }
                DetailLine(row: row, name: .detail, value: .detailValue).padding(.vertical, MemorySize.cards)
            }
        }
        .padding(.horizontal, ConstructTheme.Space.large)
        .padding(.bottom, MemorySize.parts + MemorySize.details)
    }
}

/// One metric on a card of its own: its label, its value and its note.
struct MetricTile: View {
    let metric: PageMetric

    var body: some View {
        MemorySurface {
            VStack(alignment: .leading, spacing: MemorySize.lines) {
                MetaText(metric.label)
                Text(metric.value).memoryText(.metric)
                if !metric.note.isEmpty { MetaText(metric.note) }
            }
            .padding(.horizontal, MemorySize.card)
            .padding(.vertical, ConstructTheme.Space.medium)
            // A tile fills the height of its row, so the two of a row are as tall as each other.
            .frame(maxHeight: .infinity, alignment: .topLeading)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("thing-metric")
    }
}

/// The entries of a card: the open ones up to four and the latest done ones up to two, then a row that shows the
/// rest, as the computer's page does. The line between two done ones begins under their text.
struct FoldedEntries<Item, Entry: View>: View {
    let items: [Item]
    var done: (Item) -> Bool = { _ in false }
    @ViewBuilder let entry: (Item) -> Entry
    @State private var full = false

    var body: some View {
        let shown = ThingPageText.shown(items, all: full, done: done)
        let hidden = items.count - shown.count
        ForEach(Array(shown.enumerated()), id: \.offset) { index, item in
            if index > 0 {
                let both = done(shown[index - 1]) && done(item)
                Hairline(inset: both ? MemorySize.doneInset : ConstructTheme.Space.large)
            }
            entry(item)
        }
        if hidden > 0 || full { MoreRow(full: full, hidden: hidden) { full.toggle() } }
    }
}

/// The last row of a card with more to show: "Show full history (2 more)" or "Show less".
struct MoreRow: View {
    let full: Bool
    let hidden: Int
    let toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            Text(full ? TrackedText.showLess : TrackedText.showMore(hidden))
                .memoryText(.detailValue, .primaryText)
                .padding(.horizontal, ConstructTheme.Space.large)
                .padding(.vertical, ConstructTheme.Space.medium)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

/// A row of a card: a lead, a title with the kind of the thing after it, a quiet line, and what is at its end.
struct ThingRow<Lead: View, Trail: View>: View {
    let title: String
    var kind: String?
    var sub = ""
    @ViewBuilder let lead: Lead
    @ViewBuilder let trail: Trail

    var body: some View {
        HStack(spacing: ConstructTheme.Space.medium) {
            lead
            VStack(alignment: .leading, spacing: MemorySize.lines) {
                // The kind stays beside a short name and goes under a long one.
                FlowLayout(gap: ConstructTheme.Space.extraSmall) {
                    Text(title).memoryText(.name).multilineTextAlignment(.leading)
                    if let kind { MemoryBadge(text: kind) }
                }
                if !sub.isEmpty {
                    Text(sub).memoryText(.meta, .quiet).multilineTextAlignment(.leading).lineLimit(2)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            trail
        }
        .padding(.horizontal, ConstructTheme.Space.large)
        .padding(.vertical, MemorySize.row)
        .frame(minHeight: MemorySize.menuRow)
        .contentShape(Rectangle())
    }
}

/// The quiet text at the end of a row, such as a count or a time.
struct RowEnd: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(text).memoryText(.detail, .quiet).fixedSize()
    }
}

/// The faint chevron at the end of a row that opens a page.
struct FaintChevron: View {
    var body: some View {
        FeatureIcon("MemoryChevronRight", size: MemorySize.icon)
            .foregroundColor(ConstructTheme.design(.quiet))
            .opacity(MemorySize.chevronOpacity)
    }
}

/// The tonal small button of a thing's hero that asks Construct about the thing.
struct AskButton: View {
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: ConstructTheme.Space.small) {
                FeatureIcon("MemorySparkles", size: MemorySize.icon)
                Text(ThingPageText.ask).font(Font(MemoryFont.ask.font))
            }
            .foregroundColor(ConstructTheme.design(.primaryText))
            .padding(.horizontal, ConstructTheme.Space.medium)
            .frame(height: MemorySize.askHeight)
            .background(ConstructTheme.design(.primarySoft), in: RoundedRectangle(cornerRadius: MemorySize.askRadius))
            // The area of a tap is a little taller than the button, without moving what is round it.
            .contentShape(Rectangle().inset(by: -MemorySize.entry))
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("thing-ask")
    }
}
