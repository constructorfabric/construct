import ConstructShared
import SwiftUI

/// The parts of the Construct Mobile design, drawn with the iPhone's own text and bars: cards, rows, badges, chips,
/// segmented controls, progress lines and alerts. Every size and colour comes from `ConstructTheme`.

/// The tone of a badge or an alert.
enum DesignTone {
    case neutral, outline, success, warning, danger, info, primary

    fileprivate var fill: Color {
        switch self {
        case .neutral: ConstructTheme.color(.muted)
        case .outline: Color.clear
        case .success: ConstructTheme.design(.successSoft)
        case .warning: ConstructTheme.design(.warningSoft)
        case .danger: ConstructTheme.design(.dangerSoft)
        case .info: ConstructTheme.design(.infoSoft)
        case .primary: ConstructTheme.design(.primarySoft)
        }
    }

    /// The text of a badge, and the dot before it: the dot is drawn in the colour of the text, as in the design.
    fileprivate var ink: Color {
        switch self {
        case .neutral, .outline: ConstructTheme.color(.mutedForeground)
        case .success: ConstructTheme.design(.successText)
        case .warning: ConstructTheme.design(.warningText)
        case .danger: ConstructTheme.design(.dangerText)
        case .info: ConstructTheme.design(.infoText)
        case .primary: ConstructTheme.design(.primaryText)
        }
    }
}

/// A card: the surface of a group of rows, with its border and radius.
struct DesignCard<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.none) { content }
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(ConstructTheme.color(.card))
            .clipShape(RoundedRectangle(cornerRadius: ConstructTheme.Radius.large))
            .overlay(
                RoundedRectangle(cornerRadius: ConstructTheme.Radius.large)
                    .stroke(ConstructTheme.color(.border), lineWidth: ConstructTheme.ControlSize.stroke)
            )
    }
}

/// A card with a header: a tile, a title and an action at its end.
struct TitledCard<Content: View, Action: View>: View {
    let title: String
    var tint: DesignColor?
    var icon = "checkmark"
    /// A bare icon before the title, drawn when the card has no tint and so no tile.
    var glyph: String?
    /// Whether a hairline sits between the head and the rows; the design's cards of numbers have none.
    var divided = true
    @ViewBuilder let action: Action
    @ViewBuilder let content: Content

    var body: some View {
        DesignCard {
            HStack(spacing: ConstructTheme.Space.medium) {
                if let tint {
                    DesignTile(icon: icon, tint: tint)
                } else if let glyph {
                    Image(systemName: glyph)
                        .font(.system(size: ConstructTheme.TextSize.body))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                        .accessibilityHidden(true)
                }
                Text(title)
                    .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
                    .foregroundColor(ConstructTheme.color(.foreground))
                    .accessibilityAddTraits(.isHeader)
                Spacer(minLength: ConstructTheme.Space.small)
                action
            }
            .padding(.horizontal, ConstructTheme.Space.large)
            .padding(.top, ConstructTheme.Space.medium)
            .padding(.bottom, divided ? ConstructTheme.Space.medium : ConstructTheme.Space.extraSmall)
            if divided { RowDivider(inset: ConstructTheme.Space.none) }
            content
        }
    }
}

extension TitledCard where Action == EmptyView {
    init(title: String, tint: DesignColor? = nil, icon: String = "checkmark", glyph: String? = nil,
         divided: Bool = true, @ViewBuilder content: () -> Content) {
        self.init(
            title: title, tint: tint, icon: icon, glyph: glyph, divided: divided,
            action: { EmptyView() }, content: content
        )
    }
}

/// The hairline between two rows of a card.
struct RowDivider: View {
    var inset = ConstructTheme.Space.large

    var body: some View {
        Rectangle()
            .fill(ConstructTheme.color(.border))
            .frame(height: ConstructTheme.ControlSize.stroke)
            .padding(.leading, inset)
    }
}

/// A rounded square with an icon, the lead of a row or a card.
struct DesignTile: View {
    let icon: String
    let tint: DesignColor
    var solid = false

    var body: some View {
        Image(systemName: icon)
            .font(.system(size: ConstructTheme.ControlSize.smallIcon, weight: .semibold))
            .foregroundColor(solid ? Color.white : ConstructTheme.design(tint))
            .frame(width: ConstructTheme.ControlSize.tile, height: ConstructTheme.ControlSize.tile)
            .background(
                solid ? ConstructTheme.design(tint) : ConstructTheme.design(tint).opacity(ConstructTheme.Loading.soft),
                in: RoundedRectangle(cornerRadius: ConstructTheme.Radius.small)
            )
            .accessibilityHidden(true)
    }
}

/// A round mark with a letter, the lead of a comment.
struct DesignAvatar: View {
    let letter: String
    let tint: DesignColor

    var body: some View {
        Text(letter.uppercased())
            .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
            .foregroundColor(Color.white)
            .frame(width: ConstructTheme.ControlSize.tile, height: ConstructTheme.ControlSize.tile)
            .background(ConstructTheme.design(tint), in: Circle())
            .accessibilityHidden(true)
    }
}

/// One row of a card: a title with an optional line under it, a lead, and a trailing view.
struct DesignRow<Lead: View, Trail: View>: View {
    let title: String
    var sub: String?
    var titleInk = ColorRole.foreground
    /// How many lines the line under the title may take; nil lets it take as many as it needs.
    var subLines: Int?
    @ViewBuilder let lead: Lead
    @ViewBuilder let trail: Trail

    var body: some View {
        HStack(spacing: ConstructTheme.Space.medium) {
            lead
            VStack(alignment: .leading, spacing: ConstructTheme.ControlSize.rowGap) {
                Text(title)
                    .font(.system(size: ConstructTheme.TextSize.body))
                    .foregroundColor(ConstructTheme.color(titleInk))
                    .multilineTextAlignment(.leading)
                if let sub, !sub.isEmpty {
                    Text(sub)
                        .font(.system(size: ConstructTheme.TextSize.caption))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                        .multilineTextAlignment(.leading)
                        .lineLimit(subLines)
                }
            }
            Spacer(minLength: ConstructTheme.Space.small)
            trail
        }
        .padding(.horizontal, ConstructTheme.Space.large)
        .padding(.vertical, ConstructTheme.Space.medium)
        .frame(minHeight: ConstructTheme.ControlSize.touch)
        .contentShape(Rectangle())
    }
}

/// The text at the end of a row.
struct TrailText: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(text)
            .font(.system(size: ConstructTheme.TextSize.secondary))
            .foregroundColor(ConstructTheme.color(.mutedForeground))
    }
}

/// The arrow at the end of a row that opens a page.
struct RowChevron: View {
    var body: some View {
        Image(systemName: "chevron.right")
            .font(.system(size: ConstructTheme.TextSize.caption, weight: .semibold))
            .foregroundColor(ConstructTheme.color(.mutedForeground))
            .accessibilityHidden(true)
    }
}

/// A small label: a count, a state, a tag.
struct DesignBadge: View {
    let text: String
    var tone = DesignTone.neutral
    var dot = false
    /// The smaller badge of a card in a list.
    var compact = false

    var body: some View {
        HStack(spacing: ConstructTheme.Space.extraSmall) {
            if dot {
                Circle().fill(tone.ink)
                    .frame(width: ConstructTheme.ControlSize.dot, height: ConstructTheme.ControlSize.dot)
            }
            Text(text)
                .font(.system(size: compact ? ConstructTheme.TextSize.micro : ConstructTheme.TextSize.caption,
                              weight: .semibold))
                .foregroundColor(tone.ink)
        }
        .padding(.horizontal, compact ? ConstructTheme.ControlSize.badgeCompactSide : ConstructTheme.Space.small)
        .padding(.vertical, compact ? ConstructTheme.ControlSize.rowGap / 2 : ConstructTheme.Space.extraSmall)
        .background(tone.fill, in: Capsule())
        .overlay {
            if tone == .outline {
                Capsule().stroke(ConstructTheme.color(.border), lineWidth: ConstructTheme.ControlSize.stroke)
            }
        }
        .fixedSize()
    }
}

/// A chip of a row of chips: the kinds of a page, with how many things each one holds. The open one is filled with
/// the text colour and its text takes the page's colour.
struct DesignChip: View {
    let title: String
    var count: Int?
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: ConstructTheme.ControlSize.chipGap) {
                Text(title).fontWeight(.medium)
                if let count {
                    Text(String(count)).opacity(ConstructTheme.Loading.count)
                }
            }
            .font(.system(size: ConstructTheme.TextSize.secondary))
            .foregroundColor(ConstructTheme.color(selected ? .background : .mutedForeground))
            .padding(.horizontal, ConstructTheme.Space.medium)
            .frame(minHeight: ConstructTheme.ControlSize.chip)
            .background(ConstructTheme.color(selected ? .foreground : .card), in: Capsule())
            .overlay(
                Capsule().stroke(
                    ConstructTheme.color(selected ? .foreground : .border),
                    lineWidth: ConstructTheme.ControlSize.stroke
                )
            )
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(count.map { "\(title) \($0)" } ?? title)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// A segmented control of the design: the open segment is a raised card on a track.
struct DesignSegmented<Value: Hashable>: View {
    let options: [(value: Value, title: String)]
    @Binding var selection: Value

    var body: some View {
        HStack(spacing: ConstructTheme.ControlSize.rowGap) {
            ForEach(options.indices, id: \.self) { index in
                let option = options[index]
                let open = option.value == selection
                Button { selection = option.value } label: {
                    Text(option.title)
                        .font(.system(size: ConstructTheme.TextSize.secondary, weight: open ? .semibold : .medium))
                        .foregroundColor(ConstructTheme.color(open ? .foreground : .mutedForeground))
                        .frame(maxWidth: .infinity, minHeight: ConstructTheme.ControlSize.segment)
                        .background(open ? ConstructTheme.color(.card) : Color.clear,
                                    in: RoundedRectangle(cornerRadius: ConstructTheme.Radius.small))
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(open ? .isSelected : [])
            }
        }
        .padding(ConstructTheme.ControlSize.rowGap)
        .background(ConstructTheme.design(.track), in: RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium))
        .accessibilityElement(children: .contain)
    }
}

/// The small heading above a card.
struct SectionLabel: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(text.uppercased())
            .font(.system(size: ConstructTheme.TextSize.caption, weight: .semibold))
            .foregroundColor(ConstructTheme.color(.mutedForeground))
            .padding(.horizontal, ConstructTheme.Space.extraSmall)
            .accessibilityAddTraits(.isHeader)
    }
}

/// A line of explanation under a heading or a card.
struct SectionNote: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(text)
            .font(.system(size: ConstructTheme.TextSize.secondary))
            .foregroundColor(ConstructTheme.color(.mutedForeground))
            .padding(.horizontal, ConstructTheme.Space.extraSmall)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// A coloured note with a line of text, and under it a line that says more.
struct DesignAlert: View {
    let text: String
    var tone = DesignTone.info
    var detail: String?

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.ControlSize.rowGap) {
            Text(text)
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .foregroundColor(tone.ink)
            if let detail, !detail.isEmpty {
                Text(detail)
                    .font(.system(size: ConstructTheme.TextSize.caption))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(ConstructTheme.Space.medium)
        .background(tone.fill, in: RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium))
    }
}

/// How far something is, as a line on a track.
struct ProgressLine: View {
    let fraction: Double
    let color: Color

    var body: some View {
        GeometryReader { box in
            ZStack(alignment: .leading) {
                Capsule().fill(ConstructTheme.design(.track))
                Capsule().fill(color).frame(width: box.size.width * CGFloat(min(max(fraction, 0), 1)))
            }
        }
        .frame(height: ConstructTheme.Chart.share)
        .accessibilityHidden(true)
    }
}

/// One line cut into coloured parts by their weights.
struct StackBar: View {
    let parts: [(weight: Double, color: Color)]

    var body: some View {
        let shown = parts.filter { $0.weight > 0 }
        let total = shown.reduce(0) { $0 + $1.weight }
        GeometryReader { box in
            let room = box.size.width - ConstructTheme.Chart.stackGap * CGFloat(max(shown.count - 1, 0))
            HStack(spacing: ConstructTheme.Chart.stackGap) {
                ForEach(shown.indices, id: \.self) { index in
                    Rectangle()
                        .fill(shown[index].color)
                        .frame(width: max(room * CGFloat(shown[index].weight / total), ConstructTheme.Chart.stackPart))
                }
            }
            .clipShape(Capsule())
        }
        .frame(height: ConstructTheme.Chart.stack)
        .accessibilityHidden(true)
    }
}
