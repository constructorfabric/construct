@testable import Construct
import XCTest

/// The catalogue of pages. Their order is pinned by the UI test, which reads it from the real tab bar.
final class PageTests: XCTestCase {
    func testEveryPageHasItsOwnTitleAndItsOwnIcon() {
        XCTAssertEqual(Set(Page.allCases.map(\.title)).count, Page.allCases.count)
        XCTAssertEqual(Set(Page.allCases.map(\.icon)).count, Page.allCases.count)
    }

    func testEveryIconIsInTheAssetCatalog() {
        for page in Page.allCases {
            XCTAssertNotNil(UIImage(named: page.icon), "\(page.title) has no icon \(page.icon)")
        }
    }

    /// Only a first screen with actions has a bar; no other first screen draws a title.
    func testOnlyTheChatPageHasActionsOnItsFirstScreen() {
        XCTAssertEqual(Page.allCases.filter(\.hasActions), [.chat])
    }
}
