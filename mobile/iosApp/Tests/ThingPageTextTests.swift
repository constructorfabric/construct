@testable import Construct
import ConstructShared
import XCTest

/// How a thing's page words its entries and which of them it shows first, without drawing it.
final class ThingPageTextTests: XCTestCase {
    private func item(_ id: String, done: Bool) -> PageCommitment {
        PageCommitment(id: id, kind: .action, text: id, due: nil, tone: nil, dueInDays: nil, done: done)
    }

    func testTheBackButtonNamesTheMemoryPageThePersonComesFrom() {
        XCTAssertEqual(ThingPageText.back, "Memory")
    }

    func testACardShowsFourOpenEntriesAndTwoDoneOnesBeforeShowFullHistory() {
        let items = (1...6).map { item("open\($0)", done: false) } + (1...4).map { item("done\($0)", done: true) }
        let ids = ThingPageText.shown(items, all: false).map(\.id)
        XCTAssertEqual(ids, ["open1", "open2", "open3", "open4", "done1", "done2"])
        XCTAssertEqual(ThingPageText.shown(items, all: true).count, 10)
    }

    func testAShortCardShowsAllItsEntries() {
        let items = [item("open1", done: false), item("done1", done: true)]
        XCTAssertEqual(ThingPageText.shown(items, all: false).map(\.id), ["open1", "done1"])
    }

    func testADayOfThisYearHasNoYearAndAnotherYearHasIt() {
        XCTAssertEqual(ThingPageText.day("2026-12-01", todayYear: 2026), "1 Dec")
        XCTAssertEqual(ThingPageText.day("2025-12-01", todayYear: 2026), "1 Dec 2025")
    }

    func testAToolTaughtTheProfileOnceOrManyTimes() {
        XCTAssertEqual(ThingPageText.learned(PageLearned(tool: "Zulip", count: 1)), "once")
        XCTAssertEqual(ThingPageText.learned(PageLearned(tool: "Zulip", count: 96)), "96 times")
    }

    func testEveryKindOfThingHasAnIconAndAnUnknownKindHasACircle() {
        XCTAssertEqual(ThingPageText.symbol("project"), "folder")
        XCTAssertEqual(ThingPageText.symbol("customer"), "building.2")
        XCTAssertEqual(ThingPageText.symbol("something-new"), "circle")
    }

    func testTheDueCountsNameWhatIsOverdueAndWhatIsDueSoon() {
        XCTAssertEqual(ThingPageText.dueCounts(overdue: 2, dueSoon: 1), "2 overdue · 1 due soon")
        XCTAssertEqual(ThingPageText.dueCounts(overdue: 0, dueSoon: 3), "3 due soon")
        XCTAssertNil(ThingPageText.dueCounts(overdue: 0, dueSoon: 0))
    }

    func testADoneEntryIsMarkedDone() {
        XCTAssertEqual(ThingPageText.mark(item("done1", done: true), todayYear: 2026), "Done")
        XCTAssertNil(ThingPageText.mark(item("open1", done: false), todayYear: 2026))
    }
}
