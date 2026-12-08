import ConstructShared
import SwiftUI

/// One thing of the list as a card, top to bottom: its name and when it last changed; its status; the last step
/// finished on it, or two lines of its profile; what the Time tracker counted for it; and a foot with the people who
/// work on it and the tools Construct learned it from.
struct MemoryCard: View {
    let row: MemoryRow
    let open: (String) -> Void

    private var abandoned: Bool { row.status == MemoryCardText.abandoned }

    /// The tone of a status badge: running things green, new ones blue, the rest, abandoned ones too, grey.
    static func tone(_ status: String) -> DesignTone {
        switch status {
        case "Active", "Live", "Beta": .success
        case "In development", "Pilot": .info
        default: .neutral
        }
    }

    var body: some View {
        Button { open(row.id) } label: { card.contentShape(Rectangle()) }
            .buttonStyle(.plain)
            .opacity(abandoned ? MemoryCardText.abandonedOpacity : 1)
            .accessibilityIdentifier("memory-card")
    }

    private var card: some View {
        DesignCard {
            VStack(alignment: .leading, spacing: ConstructTheme.Card.gap) {
                header
                badges
                if let lastWorked = row.lastWorked { LastWorkedBox(text: lastWorked) }
                keyFacts
                trackedLines
                foot
            }
            .padding(.horizontal, ConstructTheme.Space.large)
            .padding(.vertical, ConstructTheme.Card.padding)
        }
    }

    private var header: some View {
        HStack(alignment: .firstTextBaseline, spacing: ConstructTheme.Space.small) {
            Text(row.name)
                .font(.system(size: ConstructTheme.TextSize.body, weight: .medium))
                .foregroundColor(ConstructTheme.color(abandoned ? .mutedForeground : .foreground))
                .lineLimit(2)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let changed = row.changed {
                Text(MemoryText.ago(changed))
                    .font(.system(size: ConstructTheme.TextSize.age))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
            }
        }
    }

    @ViewBuilder private var badges: some View {
        if !row.status.isEmpty || row.trackerOnly {
            HStack(spacing: ConstructTheme.Space.small) {
                if !row.status.isEmpty {
                    let tone = Self.tone(row.status)
                    DesignBadge(text: row.status, tone: tone, dot: tone != .neutral, compact: true)
                }
                if row.trackerOnly {
                    DesignBadge(text: TrackedText.badge, tone: .outline, compact: true)
                }
            }
        }
    }

    /// The people on the leading side and the tools on the trailing side, as `.mem-foot` of the design.
    @ViewBuilder private var foot: some View {
        if !row.people.isEmpty || !row.tools.isEmpty {
            HStack(spacing: ConstructTheme.Space.small) {
                MemoryPeopleRow(people: row.people, more: Int(row.morePeople))
                Spacer(minLength: ConstructTheme.Space.none)
                ToolMarks(tools: row.tools)
            }
        }
    }

    /// Up to two lines of a thing's profile: the name of each on the left, its text on the right.
    private var keyFacts: some View {
        ForEach(Array(row.keyFacts.enumerated()), id: \.offset) { index, fact in
            if index > 0 { RowDivider(inset: ConstructTheme.Space.none) }
            HStack(alignment: .firstTextBaseline, spacing: ConstructTheme.Space.large) {
                Text(fact.label)
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                Text(fact.value)
                    .fontWeight(.medium)
                    .foregroundColor(ConstructTheme.color(.foreground))
                    .lineLimit(2)
                    .multilineTextAlignment(.trailing)
                    .frame(maxWidth: .infinity, alignment: .trailing)
            }
            .font(.system(size: ConstructTheme.TextSize.secondary))
            .padding(.vertical, ConstructTheme.Space.extraSmall)
        }
    }

    /// The time of each week and, for a thing only the Time tracker knows, its tasks and links.
    @ViewBuilder private var trackedLines: some View {
        if let weeks = row.weeks { MemoryLine(label: "Time", value: TrackedText.weeks(weeks)) }
        if let peek = row.peek {
            if !peek.tasks.isEmpty {
                MemoryLine(label: "Tasks", value: TrackedText.peek(peek.tasks, more: peek.moreTasks))
            }
            ForEach(peek.linked, id: \.kind) { group in
                MemoryLine(
                    label: TrackedText.linkedTitle(group.kind),
                    value: TrackedText.peek(group.links.map(TrackedText.link), more: group.more)
                )
            }
        }
    }
}

enum MemoryCardText {
    static let abandoned = "Abandoned"
    /// An abandoned thing is a little fainter than the others.
    static let abandonedOpacity = 0.85
    static let lastWorkedOn = "Last worked on"
}

/// The last step finished on a thing, in a box of its own. On a light card the box is the page's colour, and on a dark
/// one the second surface, as in the design.
private struct LastWorkedBox: View {
    let text: String
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.ControlSize.rowGap / 2) {
            Text(MemoryCardText.lastWorkedOn)
                .font(.system(size: ConstructTheme.TextSize.micro, weight: .medium))
                .foregroundColor(ConstructTheme.color(.mutedForeground))
            Text(text)
                .font(.system(size: ConstructTheme.TextSize.secondary, weight: .medium))
                .foregroundColor(ConstructTheme.color(.foreground))
                .multilineTextAlignment(.leading)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, ConstructTheme.Space.medium)
        .padding(.vertical, ConstructTheme.Space.small - ConstructTheme.ControlSize.rowGap / 2)
        .background(
            scheme == .dark ? ConstructTheme.design(.surface2) : ConstructTheme.color(.background),
            in: RoundedRectangle(cornerRadius: ConstructTheme.Radius.small)
        )
        .overlay(
            RoundedRectangle(cornerRadius: ConstructTheme.Radius.small)
                .stroke(ConstructTheme.color(.border), lineWidth: ConstructTheme.ControlSize.stroke)
        )
    }
}

/// The people who work on a thing: round marks that overlap, and how many more there are.
private struct MemoryPeopleRow: View {
    let people: [MemoryPerson]
    let more: Int

    /// Each mark covers the one before it by the overlap of the design, and both rings are part of that.
    private var step: CGFloat {
        -(ConstructTheme.ControlSize.personOverlap + ConstructTheme.ControlSize.personRing * 2)
    }

    var body: some View {
        if !people.isEmpty {
            HStack(spacing: ConstructTheme.Space.small) {
                HStack(spacing: step) {
                    ForEach(Array(people.enumerated()), id: \.offset) { _, person in
                        PersonMark(person: person)
                    }
                }
                if more > 0 {
                    Text("+\(more)")
                        .font(.system(size: ConstructTheme.TextSize.caption))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                }
            }
            // The ring of the first mark sits outside the edge of the content, as in the design.
            .padding(.leading, -ConstructTheme.ControlSize.personRing)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("People: " + people.map(\.name).joined(separator: ", "))
        }
    }
}

/// A round mark with the initials of a person, in a ring of the card's colour so that where marks overlap each is seen.
private struct PersonMark: View {
    let person: MemoryPerson

    var body: some View {
        Text(person.initials)
            .font(.system(size: ConstructTheme.TextSize.mark, weight: .semibold))
            .foregroundColor(Color.white)
            .frame(width: ConstructTheme.ControlSize.person, height: ConstructTheme.ControlSize.person)
            .background(ConstructTheme.slice(Int(person.shade)), in: Circle())
            .padding(ConstructTheme.ControlSize.personRing)
            .background(ConstructTheme.color(.card), in: Circle())
    }
}

/// A quiet label with its value under it, kept to the width of the card.
private struct MemoryLine: View {
    let label: String
    let value: String

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.none) {
            Text(label)
                .font(.system(size: ConstructTheme.TextSize.micro))
                .foregroundColor(ConstructTheme.color(.mutedForeground))
            Text(value)
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .foregroundColor(ConstructTheme.color(.foreground))
                .lineLimit(3)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}
