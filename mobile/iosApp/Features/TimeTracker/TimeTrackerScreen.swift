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
        .syncNoticeLabel()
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
            Text(TimeTrackerText.updated(state.updatedAt))
                .font(.system(size: ConstructTheme.TextSize.caption))
                .foregroundColor(ConstructTheme.color(.mutedForeground))
                .frame(maxWidth: .infinity)
                .accessibilityIdentifier("tracker-updated")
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
                .foregroundColor(ConstructTheme.color(.foreground))
            Text(TimeTrackerText.emptyText)
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .foregroundColor(ConstructTheme.color(.mutedForeground))
                .multilineTextAlignment(.center)
        }
        .padding(.horizontal, ConstructTheme.Space.extraLarge)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("tracker-empty")
    }
}

/// The period with its step arrows, the Day and Week switch beside it, and the way back from an earlier period.
private struct TrackerHeader: View {
    let state: TimeTrackerState
    let actions: TimeTrackerActions
    @State private var picking = false

    private var calendar: TrackerCalendar { TrackerCalendar(zone: state.zoneName) }
    private var weeks: Bool { state.span == .week }

    var body: some View {
        VStack(spacing: ConstructTheme.Space.small) {
            HStack(spacing: ConstructTheme.Space.medium) {
                HStack(spacing: ConstructTheme.Space.none) {
                    step("chevron.left", label: weeks ? "Previous week" : "Previous day", id: "tracker-previous") {
                        actions.previous()
                    }
                    Button { picking = true } label: {
                        Text(TimeTrackerText.period(rangeText, age: state.age, span: state.span))
                            .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
                            .foregroundColor(ConstructTheme.color(.foreground))
                            .multilineTextAlignment(.center)
                            .frame(maxWidth: .infinity, minHeight: ConstructTheme.ControlSize.touch)
                    }
                    .accessibilityLabel(TimeTrackerText.period(rangeText, age: state.age, span: state.span))
                    .accessibilityHint("Picks a date")
                    .accessibilityIdentifier("tracker-date")
                    step("chevron.right", label: weeks ? "Next week" : "Next day", id: "tracker-next",
                         enabled: state.canGoNext) {
                        actions.next()
                    }
                }
                DesignSegmented(
                    options: [(TrackerSpan.day, "Day"), (TrackerSpan.week, "Week")],
                    selection: Binding(get: { state.span }, set: { actions.showSpan($0) })
                )
                .frame(width: ConstructTheme.ControlSize.spanSwitch)
                .accessibilityIdentifier("tracker-span")
            }
            if !state.onToday {
                Button(TimeTrackerText.backToCurrent(state.span), action: actions.showToday)
                    .font(.system(size: ConstructTheme.TextSize.secondary, weight: .medium))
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
                .frame(width: ConstructTheme.ControlSize.step, height: ConstructTheme.ControlSize.touch)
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

    private var periodName: String { TimeTrackerText.periodName(age: state.age, span: state.span) }

    /// Where the divider of a time row starts: after its dot, as the design has it.
    private var legendInset: CGFloat {
        ConstructTheme.Space.large + ConstructTheme.ControlSize.dot + ConstructTheme.Space.medium
    }

    private func color(_ row: SpentRow, _ index: Int) -> Color {
        row.name == TimeTrackerText.noTicket ? ConstructTheme.design(.noTicket) : ConstructTheme.slice(index)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.large) {
            spentCard
            tasksCard
            if !state.activities.isEmpty {
                TrackerActivities(groups: state.activities)
            }
            if let unread = extras?.unread {
                UnreadCard(unread: unread, span: state.span)
            }
        }
    }

    private var spentCard: some View {
        TitledCard(title: TimeTrackerText.spent, tint: .catBlue, icon: "clock", divided: false) {
            DesignSegmented(
                options: [SpentBy.project, .activity, .ticket].map { ($0, TimeTrackerText.name($0)) },
                selection: Binding(get: { state.by }, set: { actions.showBy($0) })
            )
            .padding(.horizontal, ConstructTheme.Space.large)
            .padding(.vertical, ConstructTheme.Space.small)
            .accessibilityIdentifier("tracker-by")
            if state.totalMinutes == 0 {
                Text(TimeTrackerText.noTime(periodName))
                    .font(.system(size: ConstructTheme.TextSize.secondary))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                    .frame(maxWidth: .infinity)
                    .padding(ConstructTheme.Space.extraLarge)
            } else {
                HStack(alignment: .firstTextBaseline, spacing: ConstructTheme.Space.small) {
                    Text(TimeTrackerText.minutes(state.totalMinutes))
                        .font(.system(size: ConstructTheme.TextSize.display, weight: .bold))
                        .foregroundColor(ConstructTheme.color(.foreground))
                        .accessibilityIdentifier("tracker-total")
                    Text(TimeTrackerText.inTotal(periodName))
                        .font(.system(size: ConstructTheme.TextSize.secondary))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                }
                .padding(.horizontal, ConstructTheme.Space.large)
                .padding(.top, ConstructTheme.Space.small)
                .padding(.bottom, ConstructTheme.Space.medium)
                StackBar(parts: state.spent.enumerated().map { index, row in
                    (Double(row.minutes), color(row, index))
                })
                .padding(.horizontal, ConstructTheme.Space.large)
                .padding(.bottom, ConstructTheme.Space.small)
                ForEach(Array(state.spent.enumerated()), id: \.element.name) { index, row in
                    if index > 0 { RowDivider(inset: legendInset) }
                    // A ticket with a link opens in its tracker; the rest open their sessions.
                    Button {
                        if let url = URL(string: row.ticketUrl), !row.ticketUrl.isEmpty {
                            openURL(url)
                        } else {
                            actions.openRow(row.name)
                        }
                    } label: {
                        SpentRowView(row: row, grouping: state.by, color: color(row, index))
                    }
                    .buttonStyle(.plain)
                }
                Color.clear.frame(height: ConstructTheme.Space.small)
            }
        }
    }

    private var tasksCard: some View {
        TitledCard(title: TimeTrackerText.tasksTitle, divided: false) {
            if state.tasks.isEmpty {
                Text(TimeTrackerText.noTasks)
                    .font(.system(size: ConstructTheme.TextSize.secondary))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
                    .frame(maxWidth: .infinity)
                    .padding(ConstructTheme.Space.extraLarge)
            }
            ForEach(Array(state.tasks.enumerated()), id: \.offset) { index, task in
                if index > 0 { RowDivider() }
                TaskRow(
                    task: task,
                    index: index,
                    open: { actions.openTask(task) },
                    details: ticketAction(task)
                )
            }
            Color.clear.frame(height: ConstructTheme.Space.small)
        }
    }
}

/// A row of the time spent: a dot in its colour on the bar, its name, its tasks or project, and its time and share.
private struct SpentRowView: View {
    let row: SpentRow
    let grouping: SpentBy
    let color: Color

    /// A ticket names its project under it; the others count their tasks.
    private var sub: String {
        grouping == .ticket && !row.project.isEmpty ? row.project : TimeTrackerText.tasks(row.tasks)
    }

    var body: some View {
        DesignRow(
            title: row.name,
            sub: sub,
            lead: {
                Circle()
                    .fill(color)
                    .frame(width: ConstructTheme.ControlSize.dot, height: ConstructTheme.ControlSize.dot)
            },
            trail: { TrailText("\(TimeTrackerText.minutes(row.minutes)) · \(row.percent)%") }
        )
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityIdentifier("tracker-spent-\(row.name)")
    }
}
