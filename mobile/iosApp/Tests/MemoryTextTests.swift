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
        XCTAssertEqual(MemoryText.searchHint("person", space: .work), "Search colleagues…")
        XCTAssertEqual(MemoryText.space(.work), "Work")
        XCTAssertEqual(MemoryText.space(.personal), "Personal")
    }

    func testTheDueWordsFollowTheDays() {
        func next(_ days: Int32, _ tone: DueTone, _ due: String) -> String {
            MemoryText.next(MemoryNext(text: "Send it", due: due, tone: tone, dueInDays: KotlinInt(int: days)))
        }
        XCTAssertEqual(next(-2, .overdue, "2026-01-08"), "Send it · Overdue · was due 8 Jan")
        XCTAssertEqual(next(0, .soon, "2026-01-10"), "Send it · Due today")
        XCTAssertEqual(next(1, .soon, "2026-01-11"), "Send it · Due tomorrow")
        XCTAssertEqual(next(2, .soon, "2026-01-12"), "Send it · Due in 2 days · 12 Jan")
        XCTAssertEqual(next(22, .later, "2026-02-01"), "Send it · Due 1 Feb")
        XCTAssertEqual(MemoryText.next(MemoryNext(text: "Send it", due: nil, tone: nil, dueInDays: nil)), "Send it")
    }

    func testADayOfAnotherYearShowsItsYear() {
        // Today is 10 Jan 2026: a day 48 days back is in 2025.
        let next = MemoryNext(text: "Send it", due: "2025-11-23", tone: .overdue, dueInDays: KotlinInt(int: -48))
        XCTAssertEqual(MemoryText.next(next), "Send it · Overdue · was due 23 Nov 2025")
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

    func testTheEmptyAndNoMatchWords() {
        XCTAssertEqual(MemoryText.emptySpace(.personal), "Nothing in Personal yet.")
        XCTAssertEqual(MemoryText.noMatch(" acme "), "Nothing matches \"acme\".")
    }
}

/// What the Memory page shows for each state of the holder, without drawing it.
final class MemoryLayoutTests: XCTestCase {
    private func state(loading: Bool = false, facts: [MemoryFact] = [], failure: String? = nil,
                       nothingLearned: Bool = false) -> MemoryState {
        MemoryState(loading: loading, facts: facts, failure: failure, space: .work, tabs: [], kind: nil, search: "",
                    rows: [], nothingLearned: nothingLearned)
    }

    func testTheFirstReadShowsProgressUntilItAnswers() {
        XCTAssertEqual(MemoryContent.layout(for: state(loading: true)), .loading)
    }

    func testAFirstReadThatFailedShowsOnlyItsReason() {
        XCTAssertEqual(MemoryContent.layout(for: state(failure: "no")), .firstReadFailed)
        XCTAssertEqual(MemoryContent.layout(for: state(loading: true, failure: "no")), .firstReadFailed)
    }

    func testACopyWithNothingInItSaysNothingIsLearned() {
        XCTAssertEqual(MemoryContent.layout(for: state(nothingLearned: true)), .nothingLearned)
    }
}
