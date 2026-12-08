@testable import Construct
import ConstructShared
import XCTest

/// How the Memory page words its tabs, due marks and times, without drawing it.
final class MemoryTextTests: XCTestCase {
    func testAPersonIsAColleagueAtWorkAndAPersonInPersonal() {
        XCTAssertEqual(MemoryText.tab("person", space: .work), "Colleagues")
        XCTAssertEqual(MemoryText.tab("person", space: .personal), "People")
        XCTAssertEqual(MemoryText.tab("project", space: .work), "Projects")
        XCTAssertEqual(MemoryText.tab("identity", space: .personal), "Identity")
        XCTAssertEqual(MemoryText.tab("preference", space: .personal), "Preferences")
        XCTAssertEqual(MemoryText.space(.work), "Work")
        XCTAssertEqual(MemoryText.space(.personal), "Personal")
    }

    func testAKindWithNoNameIsItsKindInWordsInThePlural() {
        XCTAssertEqual(MemoryText.tab("workflow", space: .work), "Workflows")
        XCTAssertEqual(MemoryText.tab("coding_standard", space: .work), "Coding standards")
        XCTAssertEqual(MemoryText.tab("communication-style", space: .work), "Communication styles")
        XCTAssertEqual(MemoryText.tab("autonomy_policy", space: .work), "Autonomy policys")
        XCTAssertEqual(MemoryText.tab("open_source_hygiene", space: .work), "Open source hygienes")
        XCTAssertEqual(MemoryText.tab("process", space: .work), "Process")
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

    func testTheEmptyAndNothingFoundWords() {
        XCTAssertEqual(MemoryText.emptySpace(.personal), "Nothing in Personal yet.")
        XCTAssertEqual(MemoryText.nothingFound, "Nothing found")
        XCTAssertEqual(MemoryText.nothingFoundText(" acme "), "Construct doesn’t know anything about “acme” yet.")
        XCTAssertEqual(MemoryText.nothingFoundText("  "), "Construct has forgotten everything here.")
    }

    func testTheSearchBoxSaysHowManyThingsItSearches() {
        XCTAssertEqual(MemoryText.searchHint(total: 42), "Search 42 things Construct knows")
        XCTAssertEqual(MemoryText.searchHint(total: 1), "Search 1 thing Construct knows")
    }

    func testASectionIsItsKindAndHowManyThingsItHolds() {
        XCTAssertEqual(MemoryText.sectionLabel("project", space: .work, count: 9), "Projects · 9")
        XCTAssertEqual(MemoryText.sectionLabel("person", space: .work, count: 3), "Colleagues · 3")
        XCTAssertEqual(MemoryText.sectionLabel("person", space: .personal, count: 1), "People · 1")
    }

    func testAStatusBadgeIsGreenForRunningThingsAndYellowForAbandonedOnes() {
        XCTAssertEqual(MemoryCard.tone("Active"), .success)
        XCTAssertEqual(MemoryCard.tone("Beta"), .success)
        XCTAssertEqual(MemoryCard.tone("Pilot"), .info)
        XCTAssertEqual(MemoryCard.tone("Abandoned"), .warning)
        XCTAssertEqual(MemoryCard.tone("Planning"), .neutral)
    }
}
