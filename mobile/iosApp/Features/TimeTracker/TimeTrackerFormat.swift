import ConstructShared
import Foundation

/// The words and the dates of the Time tracker page. The phone counts nothing: it words what the copy holds.
enum TimeTrackerText {
    /// Whole minutes the way the computer's page shows time: `45 min`, `4 h`, `1 h 5 min`.
    static func minutes(_ value: Int32) -> String {
        if value < 60 { return "\(value) min" }
        return value % 60 == 0 ? "\(value / 60) h" : "\(value / 60) h \(value % 60) min"
    }

    static func tasks(_ count: Int32) -> String {
        count == 1 ? "1 task" : "\(count) tasks"
    }

    static let noTicket = "No ticket"

    static func ticket(_ task: TrackerTask) -> String {
        task.ticket.isEmpty ? noTicket : task.ticket
    }

    /// Whether the task has a ticket: the computer sends "No ticket" for a task without one.
    static func hasTicket(_ task: TrackerTask) -> Bool {
        !task.ticket.isEmpty && task.ticket != noTicket
    }

    static func occurrences(_ count: Int32) -> String {
        count == 1 ? "1 occurrence" : "\(count) occurrences"
    }

    static let activitiesTitle = "Activities"
    static let needsReview = "Needs review"
    static let spent = "Time spent"
    static let tasksTitle = "Tasks"
    static let noTasks = "No tasks in this period."
    static let done = "Done"
    static let openTicket = "Open ticket"
    static let noSessions = "No sessions."
    static let sessionsNotSent = "The computer has not sent these sessions yet. Sync again on Wi-Fi with it."
    static let emptyTitle = "Nothing from your computer yet"
    static let emptyText = "Pair this phone with your computer on the Settings page, and its Time tracker shows here."

    /// The period beside the step arrows: "Today · Mon, Dec 7", "Last week · Nov 30 – Dec 6". An earlier one is
    /// only its dates.
    static func period(_ range: String, age: PeriodAge, span: TrackerSpan) -> String {
        switch (age, span) {
        case (.current, .day): "Today · \(range)"
        case (.current, .week): "This week · \(range)"
        case (.previous, .day): "Yesterday · \(range)"
        case (.previous, .week): "Last week · \(range)"
        default: range
        }
    }

    /// The period as a phrase: "today", "last week", "that day".
    static func periodName(age: PeriodAge, span: TrackerSpan) -> String {
        switch (age, span) {
        case (.current, .day): "today"
        case (.current, .week): "this week"
        case (.previous, .day): "yesterday"
        case (.previous, .week): "last week"
        case (_, .day): "that day"
        default: "that week"
        }
    }

    static func inTotal(_ name: String) -> String { "in total \(name)" }

    static func noTime(_ name: String) -> String { "No time tracked \(name)" }

    /// The link back from an earlier period.
    static func backToCurrent(_ span: TrackerSpan) -> String {
        span == .week ? "Back to this week" : "Back to today"
    }

    static func notSent(_ span: TrackerSpan) -> String {
        span == .week
            ? "Your computer has not sent the Time tracker for this week."
            : "Your computer has not sent the Time tracker for this day."
    }

    /// "Updated Nov 26, 2026 at 10:30", or the words for a copy that has no time.
    static func updated(_ saved: String?) -> String {
        guard let date = SyncText.date(saved) else { return "Not updated from your computer yet." }
        return "Updated \(date.formatted(date: .abbreviated, time: .shortened))"
    }

    static func name(_ grouping: SpentBy) -> String {
        switch grouping {
        case .project: "Projects"
        case .activity: "Activity types"
        case .ticket: "Tickets"
        }
    }
}

/// The days of the computer's calendar, in the computer's time zone, as dates of the phone's own types.
struct TrackerCalendar {
    let calendar: Calendar
    private let locale: Locale

    /// A zone the phone does not know is the phone's own, as in the holder.
    init(zone: String?, locale: Locale = .current) {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = zone.flatMap(TimeZone.init(identifier:)) ?? .current
        calendar.firstWeekday = 2
        self.calendar = calendar
        self.locale = locale
    }

    /// The middle of the day, so no change of the clock moves it to another date.
    func date(_ day: TrackerDay) -> Date {
        let parts = DateComponents(year: Int(day.year), month: Int(day.month), day: Int(day.day), hour: 12)
        return calendar.date(from: parts) ?? Date()
    }

    func day(of date: Date) -> TrackerDay {
        let parts = calendar.dateComponents([.year, .month, .day], from: date)
        return TrackerDay(year: Int32(parts.year ?? 1970), month: Int32(parts.month ?? 1), day: Int32(parts.day ?? 1))
    }

    private func style(_ format: Date.FormatStyle) -> Date.FormatStyle {
        var styled = format
        styled.calendar = calendar
        styled.locale = locale
        styled.timeZone = calendar.timeZone
        return styled
    }

    /// `Wed, Dec 2` for one day, `Nov 30 – Dec 6` for a week.
    func range(_ first: TrackerDay, _ last: TrackerDay) -> String {
        guard first != last else {
            return date(first).formatted(style(.dateTime.weekday(.abbreviated).month(.abbreviated).day()))
        }
        let short = style(.dateTime.month(.abbreviated).day())
        return "\(date(first).formatted(short)) – \(date(last).formatted(short))"
    }
}
