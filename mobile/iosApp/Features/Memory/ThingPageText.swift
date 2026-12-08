import ConstructShared
import Foundation

/// The words of a thing's page, as the Android page words them.
enum ThingPageText {
    /// What the back button says: the page the person comes from, as the design's does.
    static let back = "Memory"

    /// The mark under an item: "Done" for a done one, its due words otherwise, none with no day.
    static func mark(_ item: PageCommitment, todayYear: Int) -> String? {
        if item.done { return "Done" }
        guard let due = item.due else { return nil }
        let days = item.dueInDays?.intValue ?? 0
        return MemoryText.dueMark(due: due, days: days, tone: item.tone, todayYear: todayYear)
    }

    /// "2 overdue · 1 due soon", or nil when nothing is overdue or soon.
    static func dueCounts(overdue: Int, dueSoon: Int) -> String? {
        let parts = [overdue > 0 ? "\(overdue) overdue" : nil, dueSoon > 0 ? "\(dueSoon) due soon" : nil]
        let text = parts.compactMap { $0 }.joined(separator: " · ")
        return text.isEmpty ? nil : text
    }

    /// The kind as the title of a page: a person is a colleague at work.
    static func kind(_ kind: String, space: MemorySpace) -> String {
        switch kind {
        case "project": return "Project"
        case "product": return "Product"
        case "activity": return "Activity"
        case "team": return "Team"
        case "competitor": return "Competitor"
        case "person": return space == .work ? "Colleague" : "Person"
        case "customer": return "Customer"
        case "partner": return "Partner"
        default: return kind
        }
    }

    /// How many times a tool taught the profile a thing: "once", "3 times".
    static func learned(_ item: PageLearned) -> String {
        item.count == 1 ? "once" : "\(item.count) times"
    }

    /// A `YYYY-MM-DD` day as "1 Dec", with the year when it is not the year of today: "1 Dec 2025".
    static func day(_ text: String, todayYear: Int) -> String {
        let year = Int(text.prefix(4)).map { $0 != todayYear } ?? false
        return MemoryText.day(text, withYear: year)
    }

    /// The icon of a kind of thing.
    static func symbol(_ kind: String) -> String {
        switch kind {
        case "project": "folder"
        case "product": "shippingbox"
        case "activity": "arrow.2.squarepath"
        case "team": "person.2"
        case "competitor": "scope"
        case "customer": "building.2"
        case "partner": "link"
        default: "circle"
        }
    }

    /// The entries a card shows before "Show full history": the first open ones and the latest done ones, in order.
    static func shown(_ items: [PageCommitment], all: Bool) -> [PageCommitment] {
        if all { return items }
        var open = 0
        var done = 0
        return items.filter { item in
            if item.done {
                done += 1
                return done <= Int(ThingPageKt.DONE_SHOWN)
            }
            open += 1
            return open <= Int(ThingPageKt.OPEN_SHOWN)
        }
    }

    /// Whether a question is still open or has an answer; the screen draws the answer itself.
    static func question(_ item: PageQuestion) -> String {
        item.answer.isEmpty ? "Open" : "Answered"
    }
}
