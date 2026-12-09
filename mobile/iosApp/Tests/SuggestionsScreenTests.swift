@testable import Construct
import ConstructShared
import XCTest

/// What the Suggestions page shows for a state, apart from drawing it.
final class SuggestionsScreenTests: XCTestCase {
    private func state(
        failure: String? = nil,
        read: Bool = true,
        newCount: Int32 = 0,
        doneCount: Int32 = 0
    ) -> SuggestionsState {
        SuggestionsState(
            loading: !read, failure: failure, read: read, group: .theNew, rows: [],
            newCount: newCount, inProgressCount: 0, doneCount: doneCount, card: nil
        )
    }

    func testACopyThatIsNotReadYetShowsTheSpinner() {
        XCTAssertEqual(SuggestionsContent.layout(for: state(read: false)), .loading)
    }

    func testAFirstReadThatFailedShowsOnlyItsReason() {
        XCTAssertEqual(SuggestionsContent.layout(for: state(failure: "Cannot read", read: false)), .firstReadFailed)
    }

    func testACopyWithNoSuggestionSaysSoEvenWhenAReadFailedAfterwards() {
        XCTAssertEqual(SuggestionsContent.layout(for: state()), .nothingSuggested)
        XCTAssertEqual(SuggestionsContent.layout(for: state(failure: "Cannot read")), .nothingSuggested)
    }

    func testAnyCountShowsTheLists() {
        XCTAssertEqual(SuggestionsContent.layout(for: state(doneCount: 1)), .lists)
        XCTAssertEqual(SuggestionsContent.layout(for: state(failure: "Cannot read", newCount: 2)), .lists)
    }

    func testTheChipsAreNewThenInProgressThenDone() {
        XCTAssertEqual(
            SuggestionsContent.groups.map { SuggestionLabelsKt.groupLabel(group: $0) },
            ["New", "In progress", "Done"]
        )
    }

    func testARunInProgressIsInformationAndAnyOtherNoteIsAWarning() {
        XCTAssertEqual(RowNote.working.tone, .info)
        XCTAssertEqual(RowNote.partlySubmitted.tone, .warning)
        XCTAssertEqual(RowNote.nothingSubmitted.tone, .warning)
        XCTAssertEqual(RowNote.notConfirmed.tone, .warning)
    }

    func testTheLightbulbIsInTheAssetCatalog() {
        XCTAssertNotNil(UIImage(named: "ChatSuggestions"))
    }

    func testTheBadgeShowsTheCountUpToNineAndThenNineAndAPlus() {
        XCTAssertEqual(SuggestionsButton.shown(1), "1")
        XCTAssertEqual(SuggestionsButton.shown(9), "9")
        XCTAssertEqual(SuggestionsButton.shown(10), "9+")
        XCTAssertEqual(SuggestionsButton.shown(12), "9+")
    }
}
