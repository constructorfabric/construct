import ConstructShared
import SwiftUI

/// The Time tracker screen: the computer's Time tracker as the copy on the phone holds it, in one column and read-only.
/// It shows the state it is given and loads nothing itself.
struct TimeTrackerScreen: View {
    @ObservedObject var state: FlowState<TimeTrackerState>
    let actions: TimeTrackerActions

    var body: some View {
        TimeTrackerContent(state: state.value, actions: actions)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ConstructTheme.color(.background))
            .navigationTitle(TimeTrackerText.title)
            .navigationBarTitleDisplayMode(.inline)
    }
}

/// Draws one `TimeTrackerState`.
struct TimeTrackerContent: View {
    let state: TimeTrackerState
    let actions: TimeTrackerActions

    var body: some View {
        if state.loading && !state.hasCopy && state.failure == nil {
            SyncNoticePage { ProgressView() }
        } else if state.isEmpty {
            SyncNoticePage { TrackerEmpty() }
        } else {
            page
        }
    }

    private var page: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                SyncNoticeRow()
                VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                    if let failure = state.failure {
                        Text(failure)
                            .font(.system(size: ConstructTheme.TextSize.secondary))
                            .foregroundColor(ConstructTheme.color(.destructive))
                    }
                    TrackerHeader(state: state, actions: actions)
                    if state.notSent {
                        Text(TimeTrackerText.notSent(state.span))
                            .font(.system(size: ConstructTheme.TextSize.body))
                            .foregroundColor(ConstructTheme.color(.mutedForeground))
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .accessibilityIdentifier("tracker-not-sent")
                    } else if state.sent {
                        TrackerNumbers(state: state, actions: actions)
                    }
                }
                .padding(.horizontal, ConstructTheme.Space.large)
                .padding(.bottom, ConstructTheme.Space.large)
            }
        }
    }
}

/// What the page says when the copy holds nothing from a computer: before the first copy, and after "Delete everything"
/// on the computer.
private struct TrackerEmpty: View {
    var body: some View {
        VStack(spacing: ConstructTheme.Space.medium) {
            Image(Page.dashboard.icon)
                .resizable()
                .scaledToFit()
                .frame(width: ConstructTheme.ControlSize.iconLarge, height: ConstructTheme.ControlSize.iconLarge)
            Text(TimeTrackerText.emptyTitle)
                .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
            Text(TimeTrackerText.emptyText)
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .multilineTextAlignment(.center)
        }
        .foregroundColor(ConstructTheme.color(.mutedForeground))
        .padding(.horizontal, ConstructTheme.Space.extraLarge)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("tracker-empty")
    }
}

/// The time of the last update, and the controls that move the page: day or week, back, forward, a date.
private struct TrackerHeader: View {
    let state: TimeTrackerState
    let actions: TimeTrackerActions
    @State private var picking = false

    private var calendar: TrackerCalendar { TrackerCalendar(zone: state.zoneName) }
    private var weeks: Bool { state.span == .week }

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.medium) {
            Text(TimeTrackerText.updated(state.updatedAt))
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .foregroundColor(ConstructTheme.color(.mutedForeground))
                .accessibilityIdentifier("tracker-updated")
            Picker("Show", selection: Binding(get: { state.span }, set: { actions.showSpan($0) })) {
                Text("Day").tag(TrackerSpan.day)
                Text("Week").tag(TrackerSpan.week)
            }
            .pickerStyle(.segmented)
            .accessibilityIdentifier("tracker-span")
            HStack(spacing: ConstructTheme.Space.small) {
                step("chevron.left", label: weeks ? "Previous week" : "Previous day", id: "tracker-previous") {
                    actions.previous()
                }
                Button { picking = true } label: {
                    Text(rangeText)
                        .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
                        .foregroundColor(ConstructTheme.color(.linkForeground))
                        .frame(maxWidth: .infinity, minHeight: ConstructTheme.ControlSize.touch)
                }
                .accessibilityLabel(rangeText)
                .accessibilityHint("Picks a date")
                .accessibilityIdentifier("tracker-date")
                step("chevron.right", label: weeks ? "Next week" : "Next day", id: "tracker-next",
                     enabled: state.canGoNext) {
                    actions.next()
                }
            }
            if !state.onToday {
                Button(weeks ? "This week" : "Today", action: actions.showToday)
                    .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
                    .foregroundColor(ConstructTheme.color(.linkForeground))
                    .frame(minHeight: ConstructTheme.ControlSize.touch)
                    .accessibilityIdentifier("tracker-today")
            }
        }
        .sheet(isPresented: $picking) { picker }
    }

    private var rangeText: String {
        guard let first = state.first, let last = state.last else { return "" }
        return calendar.range(first, last)
    }

    /// A step of the page. One that cannot be taken is dimmed, so the person sees that there is no later period.
    private func step(_ icon: String, label: String, id: String, enabled: Bool = true,
                      action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon)
                .frame(width: ConstructTheme.ControlSize.touch, height: ConstructTheme.ControlSize.touch)
        }
        .disabled(!enabled)
        .foregroundStyle(enabled ? ConstructTheme.color(.linkForeground) : ConstructTheme.color(.mutedForeground))
        .opacity(enabled ? 1 : ConstructTheme.Loading.dimmed)
        .accessibilityLabel(label)
        .accessibilityIdentifier(id)
    }

    /// The calendar of the computer's days, up to today: nothing is counted for the future.
    private var picker: some View {
        NavigationStack {
            DatePicker("Date", selection: dateBinding, in: ...(today ?? Date.distantFuture), displayedComponents: .date)
                .datePickerStyle(.graphical)
                .environment(\.calendar, calendar.calendar)
                .environment(\.timeZone, calendar.calendar.timeZone)
                .padding(.horizontal, ConstructTheme.Space.large)
                .accessibilityIdentifier("tracker-calendar")
                .navigationTitle("Pick a date")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Done") { picking = false }
                            .accessibilityIdentifier("tracker-calendar-done")
                    }
                }
        }
        .presentationDetents([.medium])
    }

    private var today: Date? { state.today.map(calendar.date) }

    private var dateBinding: Binding<Date> {
        Binding(
            get: { state.day.map(calendar.date) ?? Date() },
            set: { actions.pick(calendar.day(of: $0)) }
        )
    }
}

/// The time spent, added up by project, activity type or ticket, and the tasks behind it.
private struct TrackerNumbers: View {
    let state: TimeTrackerState
    let actions: TimeTrackerActions

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
            VStack(alignment: .leading, spacing: ConstructTheme.Space.medium) {
                HStack(alignment: .firstTextBaseline) {
                    Text(TimeTrackerText.spent)
                        .accessibilityAddTraits(.isHeader)
                    Spacer(minLength: ConstructTheme.Space.medium)
                    Text(TimeTrackerText.minutes(state.totalMinutes))
                        .accessibilityIdentifier("tracker-total")
                }
                .font(.system(size: ConstructTheme.TextSize.section, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.foreground))
                Picker("View time by", selection: Binding(get: { state.by }, set: { actions.showBy($0) })) {
                    ForEach([SpentBy.project, .activity, .ticket], id: \.self) { grouping in
                        Text(TimeTrackerText.name(grouping)).tag(grouping)
                    }
                }
                .pickerStyle(.segmented)
                .accessibilityIdentifier("tracker-by")
                ForEach(state.spent, id: \.name) { row in
                    SpentRowView(row: row, grouping: state.by)
                }
            }
            .padding(ConstructTheme.Space.large)
            .frame(maxWidth: .infinity, alignment: .leading)
            .card()
            VStack(alignment: .leading, spacing: ConstructTheme.Space.medium) {
                Text(TimeTrackerText.tasksTitle)
                    .font(.system(size: ConstructTheme.TextSize.section, weight: .semibold))
                    .foregroundColor(ConstructTheme.color(.foreground))
                    .accessibilityAddTraits(.isHeader)
                if state.tasks.isEmpty {
                    Text(TimeTrackerText.noTasks)
                        .font(.system(size: ConstructTheme.TextSize.secondary))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                }
                ForEach(Array(state.tasks.enumerated()), id: \.offset) { index, task in
                    TaskRow(task: task, index: index)
                }
            }
            if !state.activities.isEmpty {
                TrackerActivities(groups: state.activities)
            }
        }
    }
}

/// The activities of the common list with time in the period, by group: each with its time, its occurrences and the
/// work behind it, marked for review when a task of it is unclear.
private struct TrackerActivities: View {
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

private struct ActivityRowView: View {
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

/// A row of the time spent: its name and time, its share of the whole as a bar and a percent, and its tasks.
private struct SpentRowView: View {
    let row: SpentRow
    let grouping: SpentBy

    private var detail: String {
        let base = "\(row.percent)% · \(TimeTrackerText.tasks(row.tasks))"
        return grouping == .ticket && !row.project.isEmpty ? "\(base) · \(row.project)" : base
    }

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.ControlSize.rowGap) {
            HStack(alignment: .firstTextBaseline) {
                Text(row.name)
                    .font(.system(size: ConstructTheme.TextSize.body))
                Spacer(minLength: ConstructTheme.Space.medium)
                Text(TimeTrackerText.minutes(row.minutes))
                    .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
            }
            .foregroundColor(ConstructTheme.color(.cardForeground))
            HStack(spacing: ConstructTheme.Space.small) {
                share
                Text(detail)
                    .font(.system(size: ConstructTheme.TextSize.caption))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("tracker-spent-\(row.name)")
    }

    private var share: some View {
        ZStack(alignment: .leading) {
            Capsule().fill(ConstructTheme.color(.muted))
            Capsule()
                .fill(ConstructTheme.color(.chart1))
                .frame(width: ConstructTheme.Chart.shareWidth * CGFloat(min(max(row.percent, 0), 100)) / 100)
        }
        .frame(width: ConstructTheme.Chart.shareWidth, height: ConstructTheme.Chart.share)
        .accessibilityHidden(true)
    }
}

/// A task: its name under its project, activity type and ticket, and its time. Nothing on it can be changed.
private struct TaskRow: View {
    let task: TrackerTask
    let index: Int

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: ConstructTheme.Space.medium) {
            VStack(alignment: .leading, spacing: ConstructTheme.ControlSize.rowGap) {
                Text(task.name)
                    .font(.system(size: ConstructTheme.TextSize.body))
                    .foregroundColor(ConstructTheme.color(.foreground))
                Text("\(task.project) · \(task.activity) · \(TimeTrackerText.ticket(task))")
                    .font(.system(size: ConstructTheme.TextSize.caption))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
            }
            Spacer(minLength: ConstructTheme.Space.medium)
            Text(TimeTrackerText.minutes(task.minutes))
                .font(.system(size: ConstructTheme.TextSize.body))
                .foregroundColor(ConstructTheme.color(.foreground))
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("tracker-task-\(index)")
    }
}

private extension View {
    /// The card of the dashboard's widgets: its background, border and radius.
    func card() -> some View {
        background(ConstructTheme.color(.card))
            .clipShape(RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium))
            .overlay(
                RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium)
                    .stroke(ConstructTheme.color(.border), lineWidth: ConstructTheme.ControlSize.stroke)
            )
    }
}
