@testable import Construct
import ConstructShared
import XCTest

/// What the buttons of a suggestion's card are for a card, apart from drawing them.
final class SuggestionButtonsTests: XCTestCase {
    private let doIt = SuggestionOption(id: "do_it", label: "Do it", does: "Runs it.")
    private let logTime = SuggestionOption(id: "log_time", label: "Log my time", does: "Adds the lines.")

    private func card(
        options: [SuggestionOption] = [],
        canSettle: Bool = false,
        waiting: Bool = false,
        waitingFor: String = "",
        waitingNote: String = "",
        waitingWords: String = "",
        refused: String = "",
        words: SuggestionWords? = nil,
        draft: String = ""
    ) -> SuggestionCard {
        SuggestionCard(
            id: "s1", title: "Reply to Maria", byline: "From Maria Ivanova", group: .theNew, summary: "", where: "",
            quote: "", linked: [], known: [], timeNote: "", timeLines: [], note: .none, problem: "", answer: "",
            skills: [], options: options, cut: false, canSettle: canSettle, waiting: waiting,
            waitingFor: waitingFor, waitingNote: waitingNote, waitingWords: waitingWords, adding: false,
            refused: refused, words: words, draft: draft
        )
    }

    func testEachOptionIsAButtonAndTheFirstIsTheMainOne() {
        let layout = SuggestionButtonsLayout(card(options: [doIt, logTime], canSettle: true))
        XCTAssertEqual(layout.runs.map(\.id), ["do_it", "log_time"])
        XCTAssertEqual(layout.runs.map(\.label), ["Do it", "Log my time"])
        XCTAssertEqual(layout.runs.map(\.tone), [.filled, .tonal])
    }

    func testCloseAndDismissShowOnlyOnACardThatMayBeSettled() {
        XCTAssertTrue(SuggestionButtonsLayout(card(options: [doIt], canSettle: true)).settle)
        XCTAssertFalse(SuggestionButtonsLayout(card(options: [doIt], canSettle: false)).settle)
    }

    func testACardWithNothingToPressHasNoButtons() {
        let layout = SuggestionButtonsLayout(card())
        XCTAssertTrue(layout.runs.isEmpty)
        XCTAssertFalse(layout.settle)
    }

    func testWhileAPressWaitsTheButtonsAreOffAndTheCardSaysWhatItWaitsFor() {
        let layout = SuggestionButtonsLayout(
            card(options: [doIt], canSettle: true, waiting: true, waitingFor: "Do it", waitingNote: "Soon.")
        )
        XCTAssertFalse(layout.enabled)
        XCTAssertEqual(layout.waitingFor, "Do it")
        XCTAssertEqual(layout.waitingNote, "Soon.")
        XCTAssertNil(layout.refused)
    }

    func testARefusalIsShownAndThePersonMayPressAgain() {
        let layout = SuggestionButtonsLayout(
            card(options: [doIt], canSettle: true, refused: "The computer did not take it.")
        )
        XCTAssertTrue(layout.enabled)
        XCTAssertNil(layout.waitingFor)
        XCTAssertEqual(layout.refused, "The computer did not take it.")
    }

    func testACardThatWaitsForNothingHasNoNote() {
        let layout = SuggestionButtonsLayout(card(options: [doIt], canSettle: true))
        XCTAssertTrue(layout.enabled)
        XCTAssertNil(layout.waitingFor)
        XCTAssertNil(layout.refused)
    }

    private let reply = SuggestionWords(
        kind: .reply, label: "Tell Construct what to change", hint: "Construct carries on.", placeholder: "Say it"
    )

    func testTheFieldIsThereWhereTheComputerTakesWordsAndSendNeedsSome() {
        XCTAssertNil(SuggestionButtonsLayout(card()).words)
        let empty = SuggestionButtonsLayout(card(words: reply)).words
        XCTAssertEqual(empty?.label, "Tell Construct what to change")
        XCTAssertEqual(empty?.hint, "Construct carries on.")
        XCTAssertEqual(empty?.placeholder, "Say it")
        XCTAssertEqual(empty?.canSend, false)
        XCTAssertEqual(SuggestionButtonsLayout(card(words: reply, draft: "Shorter")).words?.canSend, true)
    }

    func testMoreWordsThanTheComputerTakesCannotBeSentAndTheFieldSaysSo() {
        let long = String(repeating: "a", count: 4001)
        let words = SuggestionButtonsLayout(card(words: reply, draft: long)).words
        XCTAssertEqual(words?.canSend, false)
        XCTAssertEqual(words?.tooLong, "Construct takes 4000 characters at most. This has 4001.")
        XCTAssertNil(SuggestionButtonsLayout(card(words: reply, draft: "Shorter")).words?.tooLong)
    }

    func testWordsThatWaitAreShownInPlaceOfTheField() {
        let layout = SuggestionButtonsLayout(
            card(waiting: true, waitingFor: "Your message", waitingWords: "Shorter", words: reply)
        )
        XCTAssertNil(layout.words)
        XCTAssertEqual(layout.waitingFor, "Your message")
        XCTAssertEqual(layout.waitingWords, "Shorter")
        XCTAssertNil(SuggestionButtonsLayout(card(waiting: true, waitingFor: "Do it")).waitingWords)
    }
}
