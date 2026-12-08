import ConstructShared
import Foundation

/// The words of a thing's page, as the Android page words them.
enum ThingPageText {
    static let ask = "Ask Construct"
    static let now = "Now"
    static let metrics = "Metrics"

    /// The title of the back button: the page below, "Memory" for the list or the kind of the thing below.
    static func back(_ below: PageBelow?) -> String {
        guard let below else { return "Memory" }
        return kind(below.kind, space: below.space)
    }

    /// The mark under an item: "Done" for a done one, its due words otherwise, none with no day.
    static func mark(_ item: PageCommitment, todayYear: Int) -> String? {
        if item.done { return "Done" }
        guard let due = item.due else { return nil }
        let days = item.dueInDays?.intValue ?? 0
        return MemoryText.dueMark(due: due, days: days, tone: item.tone, todayYear: todayYear)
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

    /// The symbol on the tile of a kind, as the design draws each kind.
    static func kindSymbol(_ kind: String) -> String {
        switch kind {
        case "project": return "folder"
        case "product": return "shippingbox"
        case "activity": return "repeat"
        case "team": return "person.3"
        case "competitor": return "scope"
        case "person": return "person"
        case "customer": return "building.2"
        case "partner": return "person.2"
        default: return "circle.grid.2x2"
        }
    }

    /// How often a tool taught the profile a thing: "once", "3 times".
    static func learnedCount(_ count: Int64) -> String {
        count == 1 ? "once" : "\(count) times"
    }

    /// The line under an answered question.
    static func answered(_ answer: String) -> String {
        "Answered: \(answer)"
    }

    /// When a question was asked: "asked 3 Jan", with the year when it is not the year of today.
    static func asked(_ text: String, todayYear: Int) -> String {
        "asked \(day(text, todayYear: todayYear))"
    }

    /// A `YYYY-MM-DD` day as "1 Dec", with the year when it is not the year of today: "1 Dec 2025".
    static func day(_ text: String, todayYear: Int) -> String {
        let year = Int(text.prefix(4)).map { $0 != todayYear } ?? false
        return MemoryText.day(text, withYear: year)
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
}
