import ConstructShared
import SwiftUI

/// A task, a row of the Tasks card: its name over its project, activity type and ticket, and its time at the end.
/// Nothing on it can be changed.
struct TaskRow: View {
    let task: TrackerTask
    let index: Int
    /// Opens the sessions behind the task.
    let open: () -> Void
    /// Opens the page of the ticket, when the page holds its details.
    var details: (() -> Void)?

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: ConstructTheme.Space.medium) {
            VStack(alignment: .leading, spacing: ConstructTheme.ControlSize.rowGap) {
                Button(action: open) {
                    Text(task.name)
                        .font(.system(size: ConstructTheme.TextSize.body, weight: .medium))
                        .foregroundColor(ConstructTheme.color(.foreground))
                        .multilineTextAlignment(.leading)
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("tracker-task-open-\(index)")
                Text(meta)
                    .font(.system(size: ConstructTheme.TextSize.caption))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                if let details {
                    Button("Open \(task.ticket)", action: details)
                        .font(.system(size: ConstructTheme.TextSize.caption, weight: .semibold))
                        .foregroundColor(ConstructTheme.color(.linkForeground))
                        .accessibilityIdentifier("tracker-ticket-\(index)")
                }
            }
            Spacer(minLength: ConstructTheme.Space.medium)
            Text(TimeTrackerText.minutes(task.minutes))
                .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.foreground))
        }
        .padding(.horizontal, ConstructTheme.Space.large)
        .padding(.vertical, ConstructTheme.Space.medium)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("tracker-task-\(index)")
    }

    /// The project, the activity type and the ticket, the ticket a link to its tracker when it has one.
    private var meta: AttributedString {
        var text = AttributedString("\(task.project) · \(task.activity) · ")
        var ticket = AttributedString(TimeTrackerText.ticket(task))
        if TimeTrackerText.hasTicket(task) {
            ticket.font = .system(size: ConstructTheme.TextSize.caption, weight: .semibold, design: .monospaced)
        }
        if !task.ticketUrl.isEmpty, let url = URL(string: task.ticketUrl) {
            ticket.link = url
            ticket.foregroundColor = ConstructTheme.color(.linkForeground)
        }
        text.append(ticket)
        return text
    }
}
