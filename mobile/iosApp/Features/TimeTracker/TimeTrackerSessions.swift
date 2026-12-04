import ConstructShared
import SwiftUI

/// The sessions behind a row of the time spent or a task, as the computer's page lists them when one is opened: when
/// each first and last counted in it, its share of it, its tool, project and ticket, and the start of its id.
struct TrackerSessionsSheet: View {
    let sessions: OpenSessions
    let close: () -> Void

    var body: some View {
        NavigationStack {
            List {
                if !sessions.sent {
                    Text(TimeTrackerText.sessionsNotSent)
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                } else if sessions.lines.isEmpty {
                    Text(TimeTrackerText.noSessions)
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                }
                ForEach(Array(sessions.lines.enumerated()), id: \.offset) { index, line in
                    VStack(alignment: .leading, spacing: ConstructTheme.ControlSize.rowGap) {
                        HStack(alignment: .firstTextBaseline) {
                            Text("\(line.start) – \(line.end)")
                                .font(.system(size: ConstructTheme.TextSize.body))
                            Spacer(minLength: ConstructTheme.Space.medium)
                            Text(TimeTrackerText.minutes(line.minutes))
                                .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
                        }
                        .foregroundColor(ConstructTheme.color(.foreground))
                        Text("\(line.tool) · \(line.project) · \(line.ticket) · \(line.session)")
                            .font(.system(size: ConstructTheme.TextSize.caption))
                            .foregroundColor(ConstructTheme.color(.mutedForeground))
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier("tracker-session-\(index)")
                }
            }
            .navigationTitle(sessions.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(TimeTrackerText.done, action: close)
                        .accessibilityIdentifier("tracker-sessions-done")
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}
