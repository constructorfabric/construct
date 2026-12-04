import ConstructShared
import SwiftUI

private enum UnreadMode: Hashable { case active, passive }

/// The apps, chats and websites that Construct cannot read: which one was in front and for how long.
struct UnreadCard: View {
    let unread: UnreadTime
    let span: TrackerSpan
    @State private var mode = UnreadMode.active

    /// A week is counted as four times the sample day.
    private var scale: Int32 { span == .week ? 4 : 1 }

    private func scaled(_ items: [UnreadItem]) -> [(item: UnreadItem, minutes: Int32)] {
        items.map { ($0, $0.minutes * scale) }
    }

    private func total(_ items: [UnreadItem]) -> Int32 {
        items.reduce(0) { $0 + $1.minutes * scale }
    }

    var body: some View {
        let list = scaled(mode == .active ? unread.active : unread.passive)
        let sum = list.reduce(0) { $0 + $1.minutes }
        let tints: [DesignColor] = [.catBlue, .catPurple, .catTeal]
        let kinds: [(UnreadKind, String)] = [(.app, "Apps"), (.chat, "Messenger chats"), (.site, "Websites")]
        TitledCard(title: "Apps Construct can't read") {
            VStack(alignment: .leading, spacing: ConstructTheme.Space.medium) {
                Text("Construct only sees which app, chat or website was in front and for how long, "
                    + "not what's inside.")
                    .font(.system(size: ConstructTheme.TextSize.caption))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                DesignSegmented(
                    options: [
                        (UnreadMode.active, "Active · \(TimeTrackerText.minutes(total(unread.active)))"),
                        (UnreadMode.passive, "Passive · \(TimeTrackerText.minutes(total(unread.passive)))")
                    ],
                    selection: $mode
                )
                if sum == 0 {
                    Text("No \(mode == .active ? "active" : "passive") time in this period.")
                        .font(.system(size: ConstructTheme.TextSize.secondary))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                } else {
                    StackBar(parts: kinds.enumerated().map { index, kind in
                        (Double(list.filter { $0.item.kind == kind.0 }.reduce(0) { $0 + $1.minutes }),
                         ConstructTheme.design(tints[index]))
                    })
                    ForEach(Array(kinds.enumerated()), id: \.offset) { index, kind in
                        group(kind.1, list.filter { $0.item.kind == kind.0 }, tint: tints[index], sum: sum,
                              widest: list.map(\.minutes).max() ?? 1)
                    }
                }
            }
            .padding(ConstructTheme.Space.large)
        }
        .accessibilityIdentifier("tracker-unread")
    }

    @ViewBuilder
    private func group(_ name: String, _ rows: [(item: UnreadItem, minutes: Int32)], tint: DesignColor, sum: Int32,
                       widest: Int32) -> some View {
        if !rows.isEmpty {
            HStack {
                Text(name).fontWeight(.semibold)
                Spacer()
                Text(TimeTrackerText.minutes(rows.reduce(0) { $0 + $1.minutes }))
            }
            .font(.system(size: ConstructTheme.TextSize.secondary))
            .foregroundColor(ConstructTheme.color(.foreground))
            ForEach(Array(rows.sorted { $0.minutes > $1.minutes }.enumerated()), id: \.offset) { _, row in
                VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
                    HStack(spacing: ConstructTheme.Space.small) {
                        Text(row.item.name)
                            .font(.system(size: ConstructTheme.TextSize.body))
                            .foregroundColor(ConstructTheme.color(.foreground))
                            .frame(maxWidth: .infinity, alignment: .leading)
                        if !row.item.via.isEmpty { DesignBadge(text: row.item.via, tone: .outline) }
                        Text("\(TimeTrackerText.minutes(row.minutes)) · \(Int(row.minutes) * 100 / Int(sum))%")
                            .font(.system(size: ConstructTheme.TextSize.caption))
                            .foregroundColor(ConstructTheme.color(.mutedForeground))
                    }
                    ProgressLine(fraction: Double(row.minutes) / Double(widest), color: ConstructTheme.design(tint))
                }
                .accessibilityElement(children: .combine)
            }
        }
    }
}
