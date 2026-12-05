import ConstructShared
import SwiftUI

/// The Time tracker screen: the computer's Time tracker as the copy on the phone holds it, in one column and read-only.
/// It shows the state it is given and loads nothing itself.
struct TimeTrackerScreen: View {
    @ObservedObject var state: FlowState<TimeTrackerState>
    let actions: TimeTrackerActions
    var extras: TrackerExtras?

    var body: some View {
        TimeTrackerContent(state: state.value, actions: actions, extras: extras)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ConstructTheme.color(.background))
    }
}

/// Draws one `TimeTrackerState`.
struct TimeTrackerContent: View {
    let state: TimeTrackerState
    let actions: TimeTrackerActions
    /// What no copy holds yet (the plan, a ticket's details, the time per app); without it the page hides those parts.
    var extras: TrackerExtras?
    @State private var view = TrackerView.mine
    @State private var ticket: String?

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
            content
        }
        .navigationDestination(isPresented: Binding(get: { openDetails != nil }, set: { if !$0 { ticket = nil } })) {
            if let details = openDetails { TicketScreen(ticket: details, span: state.span) }
        }
        .sheet(isPresented: Binding(get: { state.sessions != nil }, set: { if !$0 { actions.closeSessions() } })) {
            if let sessions = state.sessions {
                TrackerSessionsSheet(sessions: sessions, close: actions.closeSessions)
            }
        }
    }

    private var openDetails: TicketDetails? {
        ticket.flatMap { extras?.tickets[$0] }
    }

    private var content: some View {
        Group {
            VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                SyncNoticeRow()
                VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
                    if let failure = state.failure {
                        Text(failure)
                            .font(.system(size: ConstructTheme.TextSize.secondary))
                            .foregroundColor(ConstructTheme.color(.destructive))
                    }
                    if extras?.plan != nil {
                        DesignSegmented(
                            options: [(TrackerView.mine, "My tracker"), (TrackerView.plan, "Plan")],
                            selection: $view
                        )
                        .accessibilityIdentifier("tracker-view")
                    }
                    if view == .plan, let plan = extras?.plan {
                        PlanBody(plan: plan)
                    } else {
                        myTracker
                    }
                }
                .padding(.horizontal, ConstructTheme.Space.large)
                .padding(.bottom, ConstructTheme.Space.large)
            }
        }
    }

    private var myTracker: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
            TrackerHeader(state: state, actions: actions)
            if state.notSent {
                Text(TimeTrackerText.notSent(state.span))
                    .font(.system(size: ConstructTheme.TextSize.body))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityIdentifier("tracker-not-sent")
            } else if state.sent {
                TrackerNumbers(state: state, actions: actions, extras: extras) { ticket = $0 }
            }
        }
    }
}

private enum TrackerView: Hashable { case mine, plan }

/// What the page says when the copy holds nothing from a computer: before the first copy, and after "Delete everything"
/// on the computer.
private struct TrackerEmpty: View {
    var body: some View {
        VStack(spacing: ConstructTheme.Space.medium) {
            Image(Page.tracker.icon)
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
            DesignSegmented(
                options: [(TrackerSpan.day, "Day"), (TrackerSpan.week, "Week")],
                selection: Binding(get: { state.span }, set: { actions.showSpan($0) })
            )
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
    let extras: TrackerExtras?
    let openTicket: (String) -> Void
    @Environment(\.openURL) private var openURL

    /// A ticket with a link opens in its tracker; one the page holds details of opens them; else none.
    private func ticketAction(_ task: TrackerTask) -> (() -> Void)? {
        if !task.ticketUrl.isEmpty, let url = URL(string: task.ticketUrl) {
            return { openURL(url) }
        }
        return extras?.tickets[task.ticket] == nil ? nil : { openTicket(task.ticket) }
    }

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
                DesignSegmented(
                    options: [SpentBy.project, .activity, .ticket].map { ($0, TimeTrackerText.name($0)) },
                    selection: Binding(get: { state.by }, set: { actions.showBy($0) })
                )
                .accessibilityIdentifier("tracker-by")
                ForEach(state.spent, id: \.name) { row in
                    // A ticket with a link opens in its tracker; the rest open their sessions.
                    Button {
                        if let url = URL(string: row.ticketUrl), !row.ticketUrl.isEmpty {
                            openURL(url)
                        } else {
                            actions.openRow(row.name)
                        }
                    } label: {
                        SpentRowView(row: row, grouping: state.by)
                    }
                    .buttonStyle(.plain)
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
                    TaskRow(
                        task: task,
                        index: index,
                        open: { actions.openTask(task) },
                        details: ticketAction(task)
                    )
                }
            }
            if !state.activities.isEmpty {
                TrackerActivities(groups: state.activities)
            }
            if let unread = extras?.unread {
                UnreadCard(unread: unread, span: state.span)
            }
        }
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
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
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
