@testable import Construct
import ConstructShared
import XCTest

/// The words and dates of the Time tracker page: the phone words what the copy holds and counts nothing.
final class TimeTrackerFormatTests: XCTestCase {
    func testTimeIsWordedAsTheComputerWordsIt() {
        XCTAssertEqual(TimeTrackerText.minutes(45), "45 min")
        XCTAssertEqual(TimeTrackerText.minutes(240), "4 h")
        XCTAssertEqual(TimeTrackerText.minutes(65), "1 h 5 min")
    }

    func testTasksAreCounted() {
        XCTAssertEqual(TimeTrackerText.tasks(1), "1 task")
        XCTAssertEqual(TimeTrackerText.tasks(3), "3 tasks")
    }

    func testATaskHasATicketUnlessTheComputerSaysItHasNone() {
        func task(_ ticket: String) -> TrackerTask {
            TrackerTask(
                name: "Plan", product: "atlas", activity: "Planning", ticket: ticket, project: "Atlas",
                minutes: 10, sessions: 1, unclear: false, ticketUrl: ""
            )
        }
        XCTAssertTrue(TimeTrackerText.hasTicket(task("ATL-1")))
        XCTAssertFalse(TimeTrackerText.hasTicket(task("")))
        XCTAssertFalse(TimeTrackerText.hasTicket(task("No ticket")))
        XCTAssertEqual(TimeTrackerText.ticket(task("")), "No ticket")
    }

    func testAnUnsentPeriodNamesItsSpan() {
        XCTAssertTrue(TimeTrackerText.notSent(.day).hasSuffix("this day."))
        XCTAssertTrue(TimeTrackerText.notSent(.week).hasSuffix("this week."))
    }

    func testAPeriodIsNamedByHowFarBackItIs() {
        XCTAssertEqual(TimeTrackerText.period("Mon, Dec 7", age: .current, span: .day), "Today · Mon, Dec 7")
        XCTAssertEqual(TimeTrackerText.period("Sun, Dec 6", age: .previous, span: .day), "Yesterday · Sun, Dec 6")
        let week = TimeTrackerText.period("Dec 7 – Dec 13", age: .current, span: .week)
        XCTAssertEqual(week, "This week · Dec 7 – Dec 13")
        let before = TimeTrackerText.period("Nov 30 – Dec 6", age: .previous, span: .week)
        XCTAssertEqual(before, "Last week · Nov 30 – Dec 6")
        XCTAssertEqual(TimeTrackerText.period("Fri, Dec 4", age: .earlier, span: .day), "Fri, Dec 4")
        XCTAssertEqual(TimeTrackerText.period("Nov 23 – Nov 29", age: .earlier, span: .week), "Nov 23 – Nov 29")
    }

    func testThePeriodIsAPhraseForTheTotalAndTheEmptyCard() {
        XCTAssertEqual(TimeTrackerText.periodName(age: .current, span: .day), "today")
        XCTAssertEqual(TimeTrackerText.periodName(age: .previous, span: .day), "yesterday")
        XCTAssertEqual(TimeTrackerText.periodName(age: .earlier, span: .day), "that day")
        XCTAssertEqual(TimeTrackerText.periodName(age: .current, span: .week), "this week")
        XCTAssertEqual(TimeTrackerText.periodName(age: .previous, span: .week), "last week")
        XCTAssertEqual(TimeTrackerText.periodName(age: .earlier, span: .week), "that week")
        XCTAssertEqual(TimeTrackerText.inTotal("this week"), "in total this week")
        XCTAssertEqual(TimeTrackerText.noTime("yesterday"), "No time tracked yesterday")
        XCTAssertEqual(TimeTrackerText.backToCurrent(.day), "Back to today")
        XCTAssertEqual(TimeTrackerText.backToCurrent(.week), "Back to this week")
    }

    func testACopyThatNeverSyncedSaysSo() {
        XCTAssertEqual(TimeTrackerText.updated(nil), "Not updated from your computer yet.")
    }

    func testAWeekIsNamedByItsFirstAndLastDay() {
        let calendar = TrackerCalendar(zone: "Europe/Berlin", locale: Locale(identifier: "en_US"))
        let monday = TrackerDay(year: 2026, month: 11, day: 30)
        let sunday = TrackerDay(year: 2026, month: 12, day: 6)
        XCTAssertEqual(calendar.range(monday, sunday), "Nov 30 – Dec 6")
        XCTAssertEqual(calendar.range(monday, monday), "Mon, Nov 30")
    }

    func testADayRoundTripsThroughTheComputersCalendar() {
        let calendar = TrackerCalendar(zone: "Pacific/Auckland")
        let day = TrackerDay(year: 2026, month: 12, day: 1)
        XCTAssertEqual(calendar.day(of: calendar.date(day)), day)
    }
}
