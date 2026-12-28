import ConstructShared
import SwiftUI

// The parts the Memory list and a thing's page share, as the design draws them.

/// The surface of a card: with a soft shadow on the light page, and a line round it on the dark one.
struct MemorySurface<Content: View>: View {
    @ViewBuilder let content: Content
    @Environment(\.colorScheme) private var scheme

    private var shape: RoundedRectangle { RoundedRectangle(cornerRadius: MemorySize.cardRadius) }

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.none) { content }
            .frame(maxWidth: .infinity, alignment: .leading)
            .clipShape(shape)
            .background(surface)
            .overlay {
                if scheme == .dark {
                    shape.strokeBorder(ConstructTheme.design(.line), lineWidth: ConstructTheme.ControlSize.stroke)
                }
            }
    }

    @ViewBuilder private var surface: some View {
        if scheme == .dark {
            shape.fill(ConstructTheme.design(.surface))
        } else {
            let shadow = Color.black.opacity(MemorySize.shadowOpacity)
            shape.fill(ConstructTheme.design(.surface))
                .shadow(color: shadow, radius: MemorySize.shadowTight, y: MemorySize.shadowTight)
                .shadow(color: shadow, radius: MemorySize.shadowWide, y: MemorySize.shadowTight)
        }
    }
}

/// The small badge of a status, a due day or a kind. A long one is cut at the width it has.
struct MemoryBadge: View {
    let text: String
    var tone = DesignTone.neutral
    var dot = false

    private var colors: (fill: Color, ink: DesignColor) {
        switch tone {
        case .neutral: (ConstructTheme.design(.track), .ink2)
        case .outline: (Color.clear, .quiet)
        case .success: (ConstructTheme.design(.successSoft), .successText)
        case .warning: (ConstructTheme.design(.warningSoft), .warningText)
        case .danger: (ConstructTheme.design(.dangerSoft), .dangerText)
        case .info: (ConstructTheme.design(.infoSoft), .infoText)
        case .primary: (ConstructTheme.design(.primarySoft), .primaryText)
        }
    }

    var body: some View {
        HStack(spacing: ConstructTheme.Space.extraSmall) {
            if dot {
                Circle()
                    .fill(ConstructTheme.design(colors.ink))
                    .frame(width: MemorySize.badgeDot, height: MemorySize.badgeDot)
            }
            Text(text).memoryText(.micro, colors.ink).lineLimit(1)
        }
        .padding(.horizontal, ConstructTheme.ControlSize.badgeCompactSide)
        .padding(.vertical, MemorySize.badgeTop)
        .background(colors.fill, in: Capsule())
        .overlay {
            if tone == .outline {
                Capsule().strokeBorder(ConstructTheme.design(.line), lineWidth: ConstructTheme.ControlSize.stroke)
            }
        }
    }
}

/// The status of a thing as a badge, with a dot when it is a coloured one.
struct StatusBadge: View {
    let status: String

    /// The tone of a status: running things green, new ones blue, paused ones yellow, the rest grey.
    static func tone(_ status: String) -> DesignTone {
        switch status {
        case "Active", "Live", "Beta": .success
        case "In development", "Pilot": .info
        case "Paused": .warning
        default: .neutral
        }
    }

    var body: some View {
        let tone = Self.tone(status)
        MemoryBadge(text: status, tone: tone, dot: tone != .neutral)
    }
}

/// A chip of a kind with how many things it has. The open one is filled with the text colour and its text takes the
/// page's colour.
struct MemoryChip: View {
    let title: String
    var count: Int?
    let selected: Bool
    let action: () -> Void

    private var ink: Color { selected ? ConstructTheme.color(.background) : ConstructTheme.design(.ink2) }

    var body: some View {
        Button(action: action) {
            HStack(spacing: ConstructTheme.ControlSize.chipGap) {
                Text(title).font(Font(MemoryFont.detailValue.font))
                if let count {
                    Text(String(count))
                        .font(Font(MemoryFont.detail.font))
                        .opacity(ConstructTheme.Loading.count)
                }
            }
            .foregroundColor(ink)
            .padding(.horizontal, ConstructTheme.Space.medium)
            .frame(minHeight: ConstructTheme.ControlSize.chip)
            .background(ConstructTheme.design(selected ? .ink : .surface), in: Capsule())
            .overlay(
                Capsule().strokeBorder(
                    ConstructTheme.design(selected ? .ink : .line), lineWidth: ConstructTheme.ControlSize.stroke
                )
            )
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(count.map { "\(title) \($0)" } ?? title)
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
    }
}

/// The line between two entries or rows of a card, from `inset` to its end.
struct Hairline: View {
    var inset = ConstructTheme.Space.large

    var body: some View {
        Rectangle()
            .fill(ConstructTheme.design(.line))
            .frame(height: MemorySize.hairline)
            .padding(.leading, inset)
    }
}

/// The label above a group of cards.
struct GroupLabel: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(text.uppercased())
            .memoryText(.label, .quiet)
            .padding(.horizontal, ConstructTheme.Space.extraSmall)
            .accessibilityLabel(text)
            .accessibilityAddTraits(.isHeader)
    }
}

/// The name of a line of details on the leading side and its value on the trailing side. The name takes at most half.
struct DetailLine: View {
    let row: PageRow
    let name: MemoryFont
    let value: MemoryFont
    var lines: Int?

    private var ticket: Bool { ThingDetailsKt.isTicket(text: row.value) }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: ConstructTheme.Space.large) {
            Text(row.label).memoryText(name, .quiet)
            Text(row.value)
                .memoryText(ticket ? .ticket : value, ticket ? .primaryText : .ink)
                .lineLimit(lines)
                .multilineTextAlignment(.trailing)
                .frame(maxWidth: .infinity, alignment: .trailing)
        }
        .accessibilityElement(children: .combine)
    }
}

/// A part of a line of text: plain words, or words that open the page of a thing or another place.
struct LinkPart: Equatable {
    let text: String
    /// What the words open: the id of a thing. Nil for plain words.
    var opens: String?
}

/// A line of text in which some words can be tapped. A name in it is quietly underlined; a `strong` link is blue.
struct LinkText: View {
    let parts: [LinkPart]
    let look: MemoryFont
    var ink = DesignColor.ink
    var strong = false
    var struck = false
    let open: (String) -> Void

    private static let scheme = "memory-link"

    private var line: AttributedString {
        parts.enumerated().reduce(into: AttributedString()) { all, next in
            var words = AttributedString(next.element.text)
            if next.element.opens != nil {
                // The link holds the place of its part: an id of the profile may hold what a link may not.
                words.link = URL(string: "\(Self.scheme):\(next.offset)")
                if strong {
                    words.font = Font(MemoryFont.fact.font)
                } else {
                    let faint = ConstructTheme.design(ink).opacity(MemorySize.underlineOpacity)
                    words.underlineStyle = Text.LineStyle(pattern: .solid, color: faint)
                }
            }
            all += words
        }
    }

    private func follow(_ url: URL) -> OpenURLAction.Result {
        guard url.scheme == Self.scheme,
              let place = Int(url.absoluteString.dropFirst(Self.scheme.count + 1)),
              parts.indices.contains(place),
              let id = parts[place].opens
        else { return .systemAction }
        open(id)
        return .handled
    }

    var body: some View {
        Text(line)
            .strikethrough(struck)
            .memoryText(look, ink)
            .tint(ConstructTheme.design(strong ? .primaryText : ink))
            .multilineTextAlignment(.leading)
            .fixedSize(horizontal: false, vertical: true)
            .environment(\.openURL, OpenURLAction(handler: follow))
    }
}

/// A quiet line with the way to Settings in it.
struct SettingsNote: View {
    let before: String
    let link: String
    var after = ""
    let openSettings: () -> Void

    var body: some View {
        LinkText(
            parts: [LinkPart(text: before), LinkPart(text: link, opens: link), LinkPart(text: after)],
            look: .meta, ink: .quiet, strong: true
        ) { _ in openSettings() }
    }
}

/// Lays its parts out one after another and starts a new line when the next does not fit. The parts of a line are
/// centred on it, and a part wider than the whole line is given the line to fit in.
struct FlowLayout: Layout {
    var gap = ConstructTheme.Space.small
    var lineGap = ConstructTheme.Space.extraSmall

    private struct Item {
        let index: Int
        let left: CGFloat
        let size: CGSize
    }

    private struct Line {
        var items: [Item] = []
        var width: CGFloat { items.last.map { $0.left + $0.size.width } ?? 0 }
        var height: CGFloat { items.map(\.size.height).max() ?? 0 }
    }

    private func lines(_ width: CGFloat, _ subviews: Subviews) -> [Line] {
        var done: [Line] = []
        var line = Line()
        for (index, view) in subviews.enumerated() {
            let size = view.sizeThatFits(ProposedViewSize(width: width, height: nil))
            var left = line.items.isEmpty ? 0 : line.width + gap
            if left > 0, left + size.width > width {
                done.append(line)
                line = Line()
                left = 0
            }
            line.items.append(Item(index: index, left: left, size: size))
        }
        return done + [line]
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let lines = lines(proposal.width ?? .infinity, subviews)
        return CGSize(
            width: lines.map(\.width).max() ?? 0,
            height: lines.map(\.height).reduce(0, +) + lineGap * CGFloat(lines.count - 1)
        )
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var top = bounds.minY
        for line in lines(proposal.width ?? bounds.width, subviews) {
            for item in line.items {
                let middle = top + (line.height - item.size.height) / 2
                subviews[item.index].place(
                    at: CGPoint(x: bounds.minX + item.left, y: middle), proposal: ProposedViewSize(item.size)
                )
            }
            top += line.height + lineGap
        }
    }
}
