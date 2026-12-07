import ConstructShared
import SwiftUI

/// The activities of the common list with time in the period, by group: each with its time, its occurrences and the
/// work behind it, marked for review when a task of it is unclear.
struct TrackerActivities: View {
    let groups: [ActivityGroup]

    var body: some View {
        TitledCard(title: TimeTrackerText.activitiesTitle, divided: false) {
            ForEach(Array(groups.enumerated()), id: \.element.name) { groupIndex, group in
                if groupIndex > 0 { RowDivider() }
                Text(group.name)
                    .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                    .padding(.horizontal, ConstructTheme.Space.large)
                    .padding(.top, ConstructTheme.Space.medium)
                ForEach(Array(group.rows.enumerated()), id: \.element.name) { rowIndex, row in
                    if rowIndex > 0 { RowDivider() }
                    ActivityRowView(row: row)
                }
            }
            Color.clear.frame(height: ConstructTheme.Space.small)
        }
        .accessibilityIdentifier("tracker-activities")
    }
}

struct ActivityRowView: View {
    let row: ActivityRow

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: ConstructTheme.Space.medium) {
            VStack(alignment: .leading, spacing: ConstructTheme.ControlSize.rowGap) {
                Text(row.name)
                    .font(.system(size: ConstructTheme.TextSize.body))
                    .foregroundColor(ConstructTheme.color(.foreground))
                    .fixedSize(horizontal: false, vertical: true)
                if row.review {
                    Text(TimeTrackerText.needsReview)
                        .font(.system(size: ConstructTheme.TextSize.caption, weight: .semibold))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                }
                Text(([TimeTrackerText.occurrences(row.occurrences)] + row.work).joined(separator: " · "))
                    .font(.system(size: ConstructTheme.TextSize.caption))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Text(TimeTrackerText.minutes(row.minutes))
                .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.foreground))
                .fixedSize()
        }
        .padding(.horizontal, ConstructTheme.Space.large)
        .padding(.vertical, ConstructTheme.Space.small)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("tracker-activity-\(row.name)")
    }
}
