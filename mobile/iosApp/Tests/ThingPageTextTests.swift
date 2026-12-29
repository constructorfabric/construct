@testable import Construct
import ConstructShared
import XCTest

/// How a thing's page words its entries and which of them it shows first, without drawing it.
final class ThingPageTextTests: XCTestCase {
    private let nothing = PageDetails(who: nil, from: nil, to: nil, ticket: "", source: nil)
    private let omar = PageName(text: "Omar Haddad", id: "omar", you: false)
    private let you = PageName(text: "you", id: nil, you: true)
    private let zulip = PageSource(tool: "Zulip", text: "Zulip: DM with Omar")

    private func item(
        _ id: String, done: Bool, kind: CommitmentKind = .action, details: PageDetails? = nil,
        doneOn: String? = nil, doneToday: Bool = false
    ) -> PageCommitment {
        PageCommitment(
            id: id, kind: kind, text: id, due: done ? nil : "2026-02-03", tone: .later, dueInDays: 24, done: done,
            details: details ?? nothing, doneOn: doneOn, doneToday: doneToday
        )
    }

    private func shown(_ items: [PageCommitment], all: Bool) -> [String] {
        ThingPageText.shown(items, all: all, done: \.done).map(\.id)
    }

    func testACardShowsFourOpenEntriesAndTwoDoneOnesBeforeShowFullHistory() {
        let items = (1...6).map { item("open\($0)", done: false) } + (1...4).map { item("done\($0)", done: true) }
        XCTAssertEqual(shown(items, all: false), ["open1", "open2", "open3", "open4", "done1", "done2"])
        XCTAssertEqual(shown(items, all: true).count, 10)
    }

    func testAShortCardShowsAllItsEntries() {
        let items = [item("open1", done: false), item("done1", done: true)]
        XCTAssertEqual(shown(items, all: false), ["open1", "done1"])
    }

    func testADayOfThisYearHasNoYearAndAnotherYearHasIt() {
        XCTAssertEqual(ThingPageText.day("2026-12-01", todayYear: 2026), "1 Dec")
        XCTAssertEqual(ThingPageText.day("2025-12-01", todayYear: 2026), "1 Dec 2025")
        XCTAssertEqual(ThingPageText.asked("2025-12-01", todayYear: 2026), "asked 1 Dec 2025")
    }

    func testADoneEntrySaysWhenItWasDone() {
        func mark(_ item: PageCommitment) -> String? { ThingPageText.mark(item, todayYear: 2026) }
        XCTAssertEqual(mark(item("a", done: true)), "Done")
        XCTAssertEqual(mark(item("a", done: true, doneOn: "2026-01-07")), "Done 7 Jan")
        XCTAssertEqual(mark(item("a", done: true, doneOn: "2026-01-10", doneToday: true)), "Done today")
        XCTAssertEqual(mark(item("a", done: false)), "Due 3 Feb")
    }

    func testAPromiseSaysWhoMadeItToWhom() {
        func words(_ maker: PageName?, _ receiver: PageName?) -> String? {
            let details = PageDetails(who: nil, from: maker, to: receiver, ticket: "", source: nil)
            return ThingPageText.promise(details)?.map(\.text).joined()
        }
        XCTAssertEqual(words(you, omar), "You → Omar Haddad")
        XCTAssertEqual(words(omar, you), "Omar Haddad → you")
        XCTAssertEqual(words(omar, nil), "Omar Haddad → you")
        XCTAssertNil(words(nil, nil))
    }

    func testTheQuietLineOfEachKindOfEntryHasTheDesignsOrder() {
        let due = EntryMeta.due("Due 3 Feb", .outline)
        let who = EntryMeta.words([LinkPart(text: "Omar Haddad", opens: "omar")])
        let details = PageDetails(who: omar, from: nil, to: nil, ticket: "CB-1", source: zulip)
        func meta(_ kind: CommitmentKind, _ details: PageDetails) -> [EntryMeta] {
            ThingPageText.meta(item("a", done: false, kind: kind, details: details), todayYear: 2026)
        }
        XCTAssertEqual(meta(.action, details), [due, who, .ticket("CB-1"), .source(zulip)])
        XCTAssertEqual(meta(.followUp, details), [who, due, .ticket("CB-1"), .source(zulip)])
        let mine = PageDetails(who: you, from: nil, to: nil, ticket: "", source: nil)
        XCTAssertEqual(meta(.action, mine), [due])
        XCTAssertEqual(meta(.promise, nothing), [due])
    }
}
