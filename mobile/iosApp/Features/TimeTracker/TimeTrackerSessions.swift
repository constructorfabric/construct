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
                if let url = URL(string: sessions.ticketUrl), !sessions.ticketUrl.isEmpty {
                    Link(TimeTrackerText.openTicket, destination: url)
                        .foregroundColor(ConstructTheme.color(.linkForeground))
                        .accessibilityIdentifier("tracker-sessions-ticket")
                }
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
                        Text(meta(line))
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

    /// The tool, the project, the ticket (a link to its tracker when it has one) and the start of the id.
    private func meta(_ line: SessionLine) -> AttributedString {
        var text = AttributedString("\(line.tool) · \(line.project) · ")
        var ticket = AttributedString(line.ticket)
        if !line.ticketUrl.isEmpty, let url = URL(string: line.ticketUrl) {
            ticket.link = url
            ticket.foregroundColor = ConstructTheme.color(.linkForeground)
        }
        text.append(ticket)
        text.append(AttributedString(" · \(line.session)"))
        return text
    }
}
