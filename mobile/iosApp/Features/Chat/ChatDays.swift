import ConstructShared
import Foundation

/// The chats of one group of the history: the ones of a day, or of the last week, or older.
struct ChatHistoryGroup: Identifiable {
    let title: String
    let chats: [ConversationSummary]

    var id: String { title }
}

/// How the history words time: the groups of its list, the day shown at the end of a row and the day above the
/// greeting. The words are English like the rest of the app, so the formats name their language.
enum ChatDays {
    static let today = "Today"
    static let yesterday = "Yesterday"
    static let lastWeek = "Previous 7 days"
    static let earlier = "Earlier"

    /// The chats in the groups of the design, the groups newest first and each group in the order it was given. A
    /// group with no chat is left out. A chat with no readable time is among the earlier ones.
    static func groups(
        of chats: [ConversationSummary],
        now: Date = .now,
        calendar: Calendar = .current
    ) -> [ChatHistoryGroup] {
        var found: [String: [ConversationSummary]] = [:]
        for chat in chats {
            let days = date(of: chat).map { daysAgo($0, now: now, calendar: calendar) }
            found[title(daysAgo: days), default: []].append(chat)
        }
        return [today, yesterday, lastWeek, earlier].compactMap { title in
            found[title].map { ChatHistoryGroup(title: title, chats: $0) }
        }
    }

    /// The day a row shows: "Today", "Yesterday", the weekday for the last week and the date before that, with the
    /// year when it is not this one. The week stops short of the day a week ago, which a weekday would not tell from
    /// today.
    static func label(of chat: ConversationSummary, now: Date = .now, calendar: Calendar = .current) -> String {
        guard let date = date(of: chat) else { return "" }
        switch daysAgo(date, now: now, calendar: calendar) {
        case ...0: return today
        case 1: return yesterday
        case 2...6: return format("EEEE", date, calendar)
        default:
            let sameYear = calendar.component(.year, from: date) == calendar.component(.year, from: now)
            return format(sameYear ? "d MMM" : "d MMM yyyy", date, calendar)
        }
    }

    /// The day above the greeting, such as "Monday 7 December".
    static func dayLine(_ date: Date = .now, calendar: Calendar = .current) -> String {
        format("EEEE d MMMM", date, calendar)
    }

    private static func date(of chat: ConversationSummary) -> Date? {
        SyncText.date(chat.time)
    }

    /// Whole days from the day of `date` to the day of `now`; a time ahead of the clock counts as today.
    private static func daysAgo(_ date: Date, now: Date, calendar: Calendar) -> Int {
        let start = calendar.startOfDay(for: date)
        let end = calendar.startOfDay(for: now)
        return calendar.dateComponents([.day], from: start, to: end).day ?? 0
    }

    private static func title(daysAgo: Int?) -> String {
        switch daysAgo {
        case .none: return earlier
        case .some(...0): return today
        case .some(1): return yesterday
        case .some(2...6): return lastWeek
        case .some: return earlier
        }
    }

    private static func format(_ pattern: String, _ date: Date, _ calendar: Calendar) -> String {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.calendar = calendar
        formatter.timeZone = calendar.timeZone
        formatter.dateFormat = pattern
        return formatter.string(from: date)
    }
}
