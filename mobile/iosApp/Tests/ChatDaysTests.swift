@testable import Construct
import ConstructShared
import XCTest

/// The groups of the chat history and the days its rows and its greeting show, on a fixed Monday and in one time zone.
final class ChatDaysTests: XCTestCase {
    private var calendar: Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0) ?? .current
        return calendar
    }

    private func now() throws -> Date {
        try XCTUnwrap(SyncText.date("2026-12-07T10:00:00Z"))
    }

    private func chat(_ time: String, title: String = "A chat") -> ConversationSummary {
        ConversationSummary(id: "id-\(time)", title: title, time: time, origin: .phone, preview: "The answer")
    }

    func testChatsAreGroupedByDayNewestGroupFirstAndKeepTheirOrderInAGroup() throws {
        let chats = [
            chat("2026-12-07T08:00:00Z", title: "today-a"),
            chat("2026-12-07T07:00:00Z", title: "today-b"),
            chat("2026-12-06T23:30:00Z"),
            chat("2026-12-04T09:00:00Z"),
            chat("2026-12-01T09:00:00Z"),
            chat("2026-11-30T09:00:00Z")
        ]

        let groups = ChatDays.groups(of: chats, now: try now(), calendar: calendar)

        XCTAssertEqual(groups.map(\.title), ["Today", "Yesterday", "Previous 7 days", "Earlier"])
        XCTAssertEqual(groups.map { $0.chats.count }, [2, 1, 2, 1])
        XCTAssertEqual(groups[0].chats.map(\.title), ["today-a", "today-b"])
    }

    func testAGroupWithNoChatIsLeftOut() throws {
        let groups = ChatDays.groups(of: [chat("2026-12-04T09:00:00Z")], now: try now(), calendar: calendar)

        XCTAssertEqual(groups.map(\.title), ["Previous 7 days"])
        XCTAssertTrue(ChatDays.groups(of: [], now: try now(), calendar: calendar).isEmpty)
    }

    func testAChatWithNoReadableTimeIsAmongTheEarlierOnesAndAChatAheadOfTheClockIsToday() throws {
        let groups = ChatDays.groups(
            of: [chat("not a time"), chat("2026-12-08T01:00:00Z")],
            now: try now(),
            calendar: calendar
        )

        XCTAssertEqual(groups.map(\.title), ["Today", "Earlier"])
    }

    func testARowShowsTheDayOfItsChat() throws {
        let now = try now()
        func label(_ time: String) -> String { ChatDays.label(of: chat(time), now: now, calendar: calendar) }

        XCTAssertEqual(label("2026-12-07T08:00:00Z"), "Today")
        XCTAssertEqual(label("2026-12-06T23:30:00Z"), "Yesterday")
        XCTAssertEqual(label("2026-12-04T09:00:00Z"), "Friday")
        XCTAssertEqual(label("2026-12-01T09:00:00Z"), "Tuesday")
        XCTAssertEqual(label("2026-11-30T09:00:00Z"), "30 Nov")
        XCTAssertEqual(label("2025-12-30T09:00:00Z"), "30 Dec 2025")
        XCTAssertEqual(label("not a time"), "")
    }

    func testTheGreetingIsOverTheDayWithTheWeekdayDayAndMonth() throws {
        XCTAssertEqual(ChatDays.dayLine(try now(), calendar: calendar), "Monday 7 December")
    }
}
