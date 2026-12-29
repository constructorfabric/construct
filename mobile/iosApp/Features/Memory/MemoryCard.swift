import ConstructShared
import SwiftUI

/// One thing of the list as a card, top to bottom: its name and when it last changed; its status; the last step
/// finished on it, or two lines of its profile; what the Time tracker counted for it; and a foot with the people who
/// work on it and the tools Construct learned it from.
struct MemoryCard: View {
    let row: MemoryRow
    let open: (String) -> Void

    private var abandoned: Bool { row.status == MemoryCardText.abandoned }

    var body: some View {
        Button { open(row.id) } label: { card.contentShape(Rectangle()) }
            .buttonStyle(.plain)
            // Faded as one picture, so that the shadow does not show through the card.
            .compositingGroup()
            .opacity(abandoned ? MemoryCardText.abandonedOpacity : 1)
            .accessibilityIdentifier("memory-card")
    }

    private var card: some View {
        MemorySurface {
            VStack(alignment: .leading, spacing: MemorySize.parts) {
                header
                badges
                if let lastWorked = row.lastWorked { LastWorkedBox(text: lastWorked) }
                keyFacts
                trackedLines
                foot
            }
            .padding(.horizontal, ConstructTheme.Space.large)
            .padding(.vertical, MemorySize.card)
        }
    }

    private var header: some View {
        HStack(alignment: .firstTextBaseline, spacing: ConstructTheme.Space.small) {
            Text(row.name)
                .memoryText(.name, abandoned ? .quiet : .ink)
                .lineLimit(2)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let changed = row.changed {
                Text(MemoryText.ago(changed)).memoryText(.age, .quiet).fixedSize()
            }
        }
    }

    @ViewBuilder private var badges: some View {
        if !row.status.isEmpty || row.trackerOnly {
            FlowLayout {
                if !row.status.isEmpty { StatusBadge(status: row.status) }
                if row.trackerOnly { MemoryBadge(text: TrackedText.badge, tone: .outline) }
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
    @ViewBuilder private var keyFacts: some View {
        if !row.keyFacts.isEmpty {
            VStack(spacing: ConstructTheme.Space.none) {
                ForEach(Array(row.keyFacts.enumerated()), id: \.offset) { index, fact in
                    if index > 0 { Hairline(inset: ConstructTheme.Space.none) }
                    DetailLine(row: fact, name: .meta, value: .fact, lines: 2)
                        .padding(.vertical, ConstructTheme.Space.extraSmall)
                }
            }
            .padding(.vertical, MemorySize.details)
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
        let shape = RoundedRectangle(cornerRadius: MemorySize.boxRadius)
        VStack(alignment: .leading, spacing: MemorySize.boxGap) {
            Text(MemoryCardText.lastWorkedOn).memoryText(.micro, .quiet)
            Text(text).memoryText(.step).multilineTextAlignment(.leading)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, MemorySize.boxSide)
        .padding(.vertical, MemorySize.boxTop)
        .background(scheme == .dark ? ConstructTheme.design(.surface2) : ConstructTheme.color(.background), in: shape)
        .overlay(
            shape.strokeBorder(ConstructTheme.design(.line), lineWidth: ConstructTheme.ControlSize.stroke)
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
            HStack(spacing: MemorySize.parts - ConstructTheme.ControlSize.personRing) {
                HStack(spacing: step) {
                    ForEach(Array(people.enumerated()), id: \.offset) { _, person in
                        PersonMark(person: person)
                    }
                }
                if more > 0 {
                    Text("+\(more)").memoryText(.more, .quiet)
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
            .background(ConstructTheme.design(.surface), in: Circle())
    }
}

/// A quiet label with its value under it, kept to the width of the card.
private struct MemoryLine: View {
    let label: String
    let value: String

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.none) {
            Text(label).memoryText(.micro, .quiet)
            Text(value)
                .memoryText(.meta)
                .lineLimit(3)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}
