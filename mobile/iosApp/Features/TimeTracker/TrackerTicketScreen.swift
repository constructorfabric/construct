import ConstructShared
import SwiftUI

/// A ticket's page: its title, its fields, the time Construct tracked on it, its description and its comments.
struct TicketScreen: View {
    let ticket: TicketDetails
    let span: TrackerSpan

    private var fields: [(String, String)] {
        [
            ("Project", ticket.project), ("Priority", ticket.priority), ("Type", ticket.type),
            ("State", ticket.state), ("Assignee", ticket.assignee), ("Subsystem", ticket.subsystem),
            ("Fix versions", ticket.fixVersions), ("Estimation", ticket.estimation), ("Spent time", ticket.spent)
        ]
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
                    Text("\(ticket.id) · Created by \(ticket.reporter) \(ticket.created) · Updated \(ticket.updated)")
                        .font(.system(size: ConstructTheme.TextSize.caption))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                    Text(ticket.title)
                        .font(.system(size: ConstructTheme.TextSize.heading, weight: .bold))
                        .foregroundColor(ConstructTheme.color(.foreground))
                    HStack(spacing: ConstructTheme.Space.small) {
                        ForEach(ticket.tags, id: \.self) { DesignBadge(text: $0, tone: .outline) }
                    }
                }
                DesignCard {
                    ForEach(Array(fields.enumerated()), id: \.offset) { index, field in
                        if index > 0 { RowDivider() }
                        HStack(spacing: ConstructTheme.Space.large) {
                            Text(field.0).foregroundColor(ConstructTheme.color(.mutedForeground))
                            Text(field.1)
                                .fontWeight(.medium)
                                .foregroundColor(ConstructTheme.color(.foreground))
                                .frame(maxWidth: .infinity, alignment: .trailing)
                                .multilineTextAlignment(.trailing)
                        }
                        .font(.system(size: ConstructTheme.TextSize.body))
                        .padding(.horizontal, ConstructTheme.Space.large)
                        .padding(.vertical, ConstructTheme.Space.medium)
                        .accessibilityElement(children: .combine)
                    }
                }
                DesignAlert(text: "Construct tracked this ticket \(span == .week ? "this week" : "today"). "
                    + "Submitted from Construct: \(ticket.spent).")
                TitledCard(title: "Description") {
                    Text(ticket.description_.isEmpty ? "No description." : ticket.description_)
                        .font(.system(size: ConstructTheme.TextSize.body))
                        .foregroundColor(ConstructTheme.color(.foreground))
                        .padding(ConstructTheme.Space.large)
                }
                TitledCard(
                    title: "Comments",
                    action: { DesignBadge(text: "\(ticket.comments.count)", tone: .outline) },
                    content: {
                        if ticket.comments.isEmpty {
                            Text("No comments yet.")
                                .font(.system(size: ConstructTheme.TextSize.secondary))
                                .foregroundColor(ConstructTheme.color(.mutedForeground))
                                .padding(ConstructTheme.Space.large)
                        }
                        ForEach(Array(ticket.comments.enumerated()), id: \.offset) { index, comment in
                            if index > 0 { RowDivider() }
                            HStack(alignment: .top, spacing: ConstructTheme.Space.medium) {
                                DesignAvatar(letter: String(comment.who.prefix(1)), tint: .catPurple)
                                VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
                                    Text("\(comment.who) · \(comment.ago)")
                                        .font(.system(size: ConstructTheme.TextSize.caption))
                                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                                    Text(comment.text)
                                        .font(.system(size: ConstructTheme.TextSize.body))
                                        .foregroundColor(ConstructTheme.color(.foreground))
                                }
                            }
                            .padding(ConstructTheme.Space.large)
                            .accessibilityElement(children: .combine)
                        }
                    }
                )
            }
            .padding(ConstructTheme.Space.large)
        }
        .background(ConstructTheme.color(.background))
        .navigationTitle(ticket.id)
        .navigationBarTitleDisplayMode(.inline)
        .accessibilityIdentifier("tracker-ticket-page")
    }
}
