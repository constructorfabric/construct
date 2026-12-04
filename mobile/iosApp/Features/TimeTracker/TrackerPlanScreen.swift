import ConstructShared
import SwiftUI

private enum PlanSpan: Hashable { case day, week }

/// The Plan: the goals of the day or the week with how far each is, and the tasks in the four places of the matrix.
/// Read-only: the phone shows the plan, the computer keeps it.
struct PlanBody: View {
    let plan: PlanState
    @State private var span = PlanSpan.day

    private var day: Bool { span == .day }

    var body: some View {
        let goals = day ? plan.dayGoals : plan.weekGoals
        let tasks = day ? plan.dayTasks : plan.weekTasks
        VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
            DesignSegmented(options: [(PlanSpan.day, "Day"), (PlanSpan.week, "Week")], selection: $span)
            TitledCard(title: day ? "Goals for today" : "Goals for this week", tint: .catBlue) {
                if goals.isEmpty {
                    Text(day ? "No goals for today yet." : "No goals for this week yet.")
                        .font(.system(size: ConstructTheme.TextSize.secondary))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                        .padding(ConstructTheme.Space.large)
                }
                ForEach(Array(goals.enumerated()), id: \.offset) { index, goal in
                    if index > 0 { RowDivider() }
                    VStack(alignment: .leading, spacing: ConstructTheme.Space.small) {
                        HStack(spacing: ConstructTheme.Space.medium) {
                            Text(goal.text)
                                .font(.system(size: ConstructTheme.TextSize.body))
                                .frame(maxWidth: .infinity, alignment: .leading)
                            Text("\(goal.percent)%")
                                .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
                        }
                        .foregroundColor(ConstructTheme.color(.foreground))
                        ProgressLine(fraction: Double(goal.percent) / 100, color: ConstructTheme.design(.catTeal))
                    }
                    .padding(.horizontal, ConstructTheme.Space.large)
                    .padding(.vertical, ConstructTheme.Space.medium)
                    .accessibilityElement(children: .combine)
                }
            }
            Text(day ? "Today's priorities" : "This week's priorities")
                .font(.system(size: ConstructTheme.TextSize.section, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.foreground))
                .padding(.horizontal, ConstructTheme.Space.extraSmall)
                .accessibilityAddTraits(.isHeader)
            ForEach([Quadrant.do, .schedule, .delegate, .drop], id: \.self) { place in
                QuadrantCard(place: place, tasks: tasks.filter { $0.quadrant == place })
            }
        }
        .accessibilityIdentifier("tracker-plan")
    }
}

private struct QuadrantCard: View {
    let place: Quadrant
    let tasks: [PlanTask]

    private var tint: DesignColor {
        switch place {
        case .do: .catBrown
        case .schedule: .catBlue
        case .delegate: .catTeal
        case .drop: .catPurple
        }
    }

    private var title: String {
        switch place {
        case .do: "Do first"
        case .schedule: "Schedule"
        case .delegate: "Delegate"
        case .drop: "Drop"
        }
    }

    private var hint: String {
        switch place {
        case .do: "Now · Urgent · Important"
        case .schedule: "Plan it · Not urgent · Important"
        case .delegate: "Hand it over · Urgent · Not important"
        case .drop: "Let it go · Not urgent · Not important"
        }
    }

    var body: some View {
        TitledCard(
            title: title,
            tint: tint,
            action: {
                DesignBadge(text: "\(tasks.filter { !$0.done }.count)", tone: place == .do ? .danger : .outline,
                            dot: true)
            },
            content: {
                Text(hint)
                    .font(.system(size: ConstructTheme.TextSize.caption))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                    .padding(.horizontal, ConstructTheme.Space.large)
                    .padding(.top, ConstructTheme.Space.small)
                if tasks.isEmpty {
                    Text("Nothing here")
                        .font(.system(size: ConstructTheme.TextSize.secondary))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                        .padding(ConstructTheme.Space.large)
                }
                ForEach(Array(tasks.enumerated()), id: \.offset) { index, task in
                    if index > 0 { RowDivider() }
                    DesignRow(
                        title: task.title,
                        sub: task.whenText,
                        titleInk: task.done ? .mutedForeground : .foreground,
                        lead: { EmptyView() },
                        trail: { TrailText(task.done ? "Done" : task.project) }
                    )
                    .accessibilityElement(children: .combine)
                }
            }
        )
    }
}
