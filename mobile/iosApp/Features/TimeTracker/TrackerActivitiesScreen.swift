import ConstructShared
import SwiftUI

/// The activities of the common list with time in the period, by group: each with its time, its occurrences and the
/// work behind it, marked for review when a task of it is unclear.
struct TrackerActivities: View {
    let groups: [ActivityGroup]

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.medium) {
            Text(TimeTrackerText.activitiesTitle)
                .font(.system(size: ConstructTheme.TextSize.section, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.foreground))
                .accessibilityAddTraits(.isHeader)
            ForEach(groups, id: \.name) { group in
                Text(group.name)
                    .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
                    .foregroundColor(ConstructTheme.color(.foreground))
                ForEach(group.rows, id: \.name) { row in
                    ActivityRowView(row: row)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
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
                .font(.system(size: ConstructTheme.TextSize.body))
                .foregroundColor(ConstructTheme.color(.foreground))
                .fixedSize()
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("tracker-activity-\(row.name)")
    }
}
