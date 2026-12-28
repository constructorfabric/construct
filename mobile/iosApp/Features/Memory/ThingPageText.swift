import ConstructShared
import Foundation

/// The words of a thing's page, as the Android page words them.
enum ThingPageText {
    static let ask = "Ask Construct"
    static let more = "More"
    static let now = "Now"
    static let metrics = "Metrics"

    /// The title of the back button: the page below, "Memory" for the list or the kind of the thing below.
    static func back(_ below: PageBelow?) -> String {
        guard let below else { return "Memory" }
        return kind(below.kind, space: below.space)
    }

    /// The mark under an item: when a done one was done, its due words otherwise, none with no day.
    static func mark(_ item: PageCommitment, todayYear: Int) -> String? {
        if item.doneToday { return "Done today" }
        if item.done { return item.doneOn.map { "Done \(day($0, todayYear: todayYear))" } ?? "Done" }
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

    /// The icon on the tile of a kind, as the design draws each kind.
    static func kindIcon(_ kind: String) -> String {
        switch kind {
        case "project": return "MemoryFolder"
        case "product": return "MemoryPackage"
        case "activity": return "MemoryRepeat"
        case "team": return "MemoryUsers"
        case "competitor": return "MemoryTarget"
        case "person": return "MemoryUser"
        case "customer": return "MemoryBuilding"
        case "partner": return "MemoryHandshake"
        default: return "MemoryLayers"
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
    static func shown<Item>(_ items: [Item], all: Bool, done: (Item) -> Bool) -> [Item] {
        if all { return items }
        var openCount = 0
        var doneCount = 0
        return items.filter { item in
            if done(item) {
                doneCount += 1
                return doneCount <= Int(ThingPageKt.DONE_SHOWN)
            }
            openCount += 1
            return openCount <= Int(ThingPageKt.OPEN_SHOWN)
        }
    }

    /// A name: a link to its page when it has one.
    static func name(_ name: PageName) -> LinkPart {
        LinkPart(text: name.text, opens: name.id)
    }

    /// Who promised it to whom: "You → Omar Haddad", "Priya Shah → you". Nil when the profile names no one.
    static func promise(_ details: PageDetails) -> [LinkPart]? {
        if details.from == nil && details.to == nil { return nil }
        let maker = details.from.flatMap { $0.you ? nil : name($0) } ?? LinkPart(text: "You")
        let receiver = details.to.flatMap { $0.you ? nil : name($0) } ?? LinkPart(text: "you")
        return [maker, LinkPart(text: " → "), receiver]
    }

    /// The parts of the quiet line of an action, a promise or a follow-up, in the design's order for each.
    static func meta(_ item: PageCommitment, todayYear: Int) -> [EntryMeta] {
        let due = mark(item, todayYear: todayYear).map { EntryMeta.due($0, DueBadge.tone(item.tone, done: item.done)) }
        let who = item.details.who.flatMap { $0.you ? nil : EntryMeta.words([name($0)]) }
        let promised = promise(item.details).map(EntryMeta.words)
        let rest = [ticket(item.details.ticket), item.details.source.map(EntryMeta.source)]
        let lead: [EntryMeta?]
        switch item.kind {
        case .action: lead = [due, who]
        case .promise: lead = [promised ?? who, due]
        case .followUp: lead = [who, due]
        }
        return (lead + rest).compactMap { $0 }
    }

    /// The day of a decision, who took it and where it was read.
    static func meta(_ decision: PageDecision, todayYear: Int) -> [EntryMeta] {
        [
            words(day(decision.date, todayYear: todayYear)),
            decision.details.who.map { .words([name($0)]) },
            decision.details.source.map(EntryMeta.source)
        ].compactMap { $0 }
    }

    /// Who asked a question and when.
    static func meta(_ question: PageQuestion, todayYear: Int) -> [EntryMeta] {
        [
            question.details.who.map { .words([name($0)]) },
            words(asked(question.askedAt, todayYear: todayYear))
        ].compactMap { $0 }
    }

    /// Since when a person works on the thing, and the ticket of the work.
    static func meta(_ person: PageWorking, todayYear: Int) -> [EntryMeta] {
        [person.since.flatMap { words("Since \(day($0, todayYear: todayYear))") }, ticket(person.ticket)]
            .compactMap { $0 }
    }

    /// A person and what they do on the thing: "Daniel Kim — Reading tools in the background".
    static func work(_ person: PageWorking) -> [LinkPart] {
        let name = LinkPart(text: person.name, opens: person.id)
        return person.what.isEmpty ? [name] : [name, LinkPart(text: " — \(person.what)")]
    }

    private static func words(_ text: String) -> EntryMeta? { .words([LinkPart(text: text)]) }

    private static func ticket(_ id: String) -> EntryMeta? { id.isEmpty ? nil : .ticket(id) }
}

/// One part of the quiet line under an entry.
enum EntryMeta: Equatable {
    case words([LinkPart])
    case due(String, DesignTone)
    case ticket(String)
    case source(PageSource)
}
