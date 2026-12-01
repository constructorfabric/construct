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

    func testAnUnsentPeriodNamesItsSpan() {
        XCTAssertTrue(TimeTrackerText.notSent(.day).hasSuffix("this day."))
        XCTAssertTrue(TimeTrackerText.notSent(.week).hasSuffix("this week."))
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
