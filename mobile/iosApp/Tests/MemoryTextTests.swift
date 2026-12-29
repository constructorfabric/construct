@testable import Construct
import ConstructShared
import XCTest

/// How the Memory page words its tabs, due marks and times, without drawing it.
final class MemoryTextTests: XCTestCase {
    func testAPersonOfWorkIsAColleagueAndOneOfPersonalIsAPerson() {
        XCTAssertEqual(MemoryText.tab("person"), "Colleagues")
        XCTAssertEqual(MemoryText.tab(MemoryRowsKt.PERSONAL_PEOPLE), "People")
        XCTAssertEqual(MemoryText.tab("project"), "Projects")
        XCTAssertEqual(MemoryText.tab("identity"), "Identity")
        XCTAssertEqual(MemoryText.tab("preference"), "Preferences")
    }

    func testAKindWithNoNameIsItsKindInWordsInThePlural() {
        XCTAssertEqual(MemoryText.tab("workflow"), "Workflows")
        XCTAssertEqual(MemoryText.tab("coding_standard"), "Coding standards")
        XCTAssertEqual(MemoryText.tab("communication-style"), "Communication styles")
        XCTAssertEqual(MemoryText.tab("autonomy_policy"), "Autonomy policys")
        XCTAssertEqual(MemoryText.tab("open_source_hygiene"), "Open source hygienes")
        XCTAssertEqual(MemoryText.tab("process"), "Process")
    }

    func testTheDueWordsFollowTheDays() {
        func mark(_ days: Int, _ tone: DueTone, _ due: String) -> String {
            MemoryText.dueMark(due: due, days: days, tone: tone, todayYear: 2026)
        }
        XCTAssertEqual(mark(-2, .overdue, "2026-01-08"), "Overdue · was due 8 Jan")
        XCTAssertEqual(mark(0, .soon, "2026-01-10"), "Due today")
        XCTAssertEqual(mark(1, .soon, "2026-01-11"), "Due tomorrow")
        XCTAssertEqual(mark(2, .soon, "2026-01-12"), "Due in 2 days · 12 Jan")
        XCTAssertEqual(mark(22, .later, "2026-02-01"), "Due 1 Feb")
    }

    func testADayOfAnotherYearShowsItsYear() {
        // Today is 10 Jan 2026: a day 48 days back is in 2025.
        let mark = MemoryText.dueMark(due: "2025-11-23", days: -48, tone: .overdue, todayYear: 2026)
        XCTAssertEqual(mark, "Overdue · was due 23 Nov 2025")
    }

    func testTheAgoWords() {
        XCTAssertEqual(MemoryText.ago(Ago(unit: .now, count: 0, date: nil)), "Just now")
        XCTAssertEqual(MemoryText.ago(Ago(unit: .minutes, count: 5, date: nil)), "5 min ago")
        XCTAssertEqual(MemoryText.ago(Ago(unit: .hours, count: 2, date: nil)), "2 h ago")
        XCTAssertEqual(MemoryText.ago(Ago(unit: .yesterday, count: 0, date: nil)), "Yesterday")
        XCTAssertEqual(MemoryText.ago(Ago(unit: .days, count: 3, date: nil)), "3 days ago")
        XCTAssertEqual(MemoryText.ago(Ago(unit: .lastWeek, count: 0, date: nil)), "Last week")
        XCTAssertEqual(MemoryText.ago(Ago(unit: .weeks, count: 3, date: nil)), "3 weeks ago")
        XCTAssertEqual(MemoryText.ago(Ago(unit: .date, count: 0, date: "2025-09-01")), "1 Sep 2025")
    }

    func testTheNothingFoundWords() {
        XCTAssertEqual(MemoryText.nothingFound, "Nothing found")
        XCTAssertEqual(MemoryText.nothingFoundText(" acme "), "Construct doesn’t know anything about “acme” yet.")
        XCTAssertEqual(MemoryText.nothingFoundText("  "), "Construct has forgotten everything here.")
    }

    func testTheSearchBoxSaysHowManyThingsItSearches() {
        XCTAssertEqual(MemoryText.searchHint(total: 42), "Search 42 things Construct knows")
        XCTAssertEqual(MemoryText.searchHint(total: 1), "Search 1 thing Construct knows")
    }

    func testASectionIsItsKindAndHowManyThingsItHolds() {
        XCTAssertEqual(MemoryText.sectionLabel("project", count: 9), "Projects · 9")
        XCTAssertEqual(MemoryText.sectionLabel("person", count: 3), "Colleagues · 3")
        XCTAssertEqual(MemoryText.sectionLabel(MemoryRowsKt.PERSONAL_PEOPLE, count: 1), "People · 1")
    }

    func testTheBackOfAPageNamesThePageBelow() {
        XCTAssertEqual(ThingPageText.back(nil), "Memory")
        XCTAssertEqual(ThingPageText.back(PageBelow(kind: "project", space: .work)), "Project")
        XCTAssertEqual(ThingPageText.back(PageBelow(kind: "person", space: .personal)), "Person")
        XCTAssertEqual(ThingPageText.back(PageBelow(kind: "person", space: .work)), "Colleague")
    }

    func testAToolTaughtOnceOrMoreTimes() {
        XCTAssertEqual(ThingPageText.learnedCount(1), "once")
        XCTAssertEqual(ThingPageText.learnedCount(3), "3 times")
    }

    func testEachKindHasItsIconAndTheAppHoldsIt() {
        XCTAssertEqual(ThingPageText.kindIcon("partner"), "MemoryHandshake")
        XCTAssertEqual(ThingPageText.kindIcon("project"), "MemoryFolder")
        XCTAssertEqual(ThingPageText.kindIcon("identity"), "MemoryLayers")
        let kinds = ["project", "product", "activity", "team", "competitor", "person", "customer", "partner", "other"]
        for kind in kinds {
            XCTAssertNotNil(UIImage(named: ThingPageText.kindIcon(kind)), "no icon for \(kind)")
        }
    }

    func testAToolIsMarkedByItsFirstLetter() {
        XCTAssertEqual(ToolMark.letter("editor"), "E")
        XCTAssertEqual(ToolMark.letter("slack"), "S")
        XCTAssertEqual(ToolMark.letter(""), "")
        XCTAssertEqual(ToolMark.readFrom(["slack", "editor"]), "Read from slack, editor")
    }

    func testAStatusBadgeIsGreenForRunningThingsAndPlainForAbandonedOnes() {
        XCTAssertEqual(StatusBadge.tone("Active"), .success)
        XCTAssertEqual(StatusBadge.tone("Beta"), .success)
        XCTAssertEqual(StatusBadge.tone("Pilot"), .info)
        XCTAssertEqual(StatusBadge.tone("Paused"), .warning)
        XCTAssertEqual(StatusBadge.tone("Abandoned"), .neutral)
        XCTAssertEqual(StatusBadge.tone("Planning"), .neutral)
    }
}
