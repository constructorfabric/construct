import SwiftUI
import UIKit

/// The sizes and gaps of the Memory pages of the design that the other pages do not use.
enum MemorySize {
    /// Between two cards of a section and two metrics.
    static let cards: CGFloat = 10
    /// The space above and under the content of a card of the list, and above the head of a card of a page.
    static let card: CGFloat = 14
    /// Between the parts of a card of the list.
    static let parts: CGFloat = 6
    /// The space the design leaves above and under a list of details.
    static let details: CGFloat = 15
    /// The space above and under a row.
    static let row: CGFloat = 11
    /// Between the text of an entry and its quiet line.
    static let entry: CGFloat = 5
    /// Between two lines of one part.
    static let lines: CGFloat = 2
    /// Above and under the row of chips.
    static let chips: CGFloat = 2
    /// The thickness of a line between two entries.
    static let hairline: CGFloat = 0.5
    /// How far from the side of a card a line begins: under the text of a done entry, a linked thing and a tool.
    static let doneInset: CGFloat = 50
    static let relatedInset: CGFloat = 64
    static let toolInset: CGFloat = 60
    static let cardRadius: CGFloat = 12
    static let boxRadius: CGFloat = 8
    static let searchRadius: CGFloat = 10
    /// The box of the last step of a card.
    static let boxSide: CGFloat = 10
    static let boxTop: CGFloat = 7
    static let boxGap: CGFloat = 1
    static let badgeDot: CGFloat = 6
    static let badgeTop: CGFloat = 1
    /// The tile that leads a thing's page and the small one of a row: their corners and icons.
    static let tileRadius: CGFloat = 9
    static let tileIcon: CGFloat = 19
    static let tileSmallRadius: CGFloat = 7
    static let tileSmallIcon: CGFloat = 16
    static let icon: CGFloat = 18
    /// The three dots of the bar that open the menu of a thing.
    static let moreIcon: CGFloat = 22
    /// The icon of a search that finds nothing.
    static let emptyIcon: CGFloat = 34
    /// The initials on the round mark that leads a person's page.
    static let avatarText: CGFloat = 13
    static let askHeight: CGFloat = 34
    static let askRadius: CGFloat = 9
    /// The menu of a thing: its sides, corners, grabber, icons and rows.
    static let menuSide: CGFloat = 20
    static let menuRadius: CGFloat = 14
    static let menuIcon: CGFloat = 20
    static let menuRow: CGFloat = 48
    /// The height of the menu until it is measured.
    static let menuHeight: CGFloat = 150
    static let grabberWidth: CGFloat = 36
    static let grabberHeight: CGFloat = 5
    static let chevronOpacity: Double = 0.55
    /// How strong the line under a name that opens a page is.
    static let underlineOpacity: Double = 0.35
    /// The soft shadow under a card of the light theme: two of them, one a little wider.
    static let shadowOpacity: Double = 0.06
    static let shadowTight: CGFloat = 1
    static let shadowWide: CGFloat = 1.5
}

/// The texts of the Memory pages of the design: size, weight and line. A colour is not part of them.
enum MemoryFont {
    /// The name of a thing on its page, and the value of a metric.
    case hero, metric
    /// The title of the menu of a thing, and of a card.
    case menu, title
    /// The text of a page, and the name of a row or a card.
    case text, name
    /// The label of a section, the button of a thing's page, and a line of its details with its value.
    case label, ask, detail, detailValue
    /// The step a thing was last worked on, a quiet line, and a line of a card's key facts.
    case step, meta, fact
    /// When a card last changed, how many more people, and the label of a box.
    case age, more, micro
    case ticket

    /// The space the design takes from, or adds to, each letter.
    fileprivate var tracking: CGFloat {
        switch self {
        case .hero: -0.48
        case .metric: -0.22
        case .label: 0.39
        default: 0
        }
    }

    private var look: (size: CGFloat, weight: UIFont.Weight) {
        switch self {
        case .hero: (24, .bold)
        case .metric: (22, .bold)
        case .menu: (18, .semibold)
        case .title: (17, .semibold)
        case .text: (15, .regular)
        case .name: (15, .medium)
        case .label: (13, .medium)
        case .ask: (14, .semibold)
        case .detail: (14, .regular)
        case .detailValue: (14, .medium)
        case .step: (13.5, .medium)
        case .meta: (13, .regular)
        case .fact: (13, .medium)
        case .age: (12.5, .regular)
        case .more: (11.5, .regular)
        case .micro: (11, .medium)
        case .ticket: (12, .semibold)
        }
    }

    var font: UIFont {
        self == .ticket
            ? .monospacedSystemFont(ofSize: look.size, weight: look.weight)
            : .systemFont(ofSize: look.size, weight: look.weight)
    }

    /// What the design's line, 1.4 of the text (1.15 of the large title), adds to the line of the phone's own font.
    fileprivate var extraLine: CGFloat {
        max(look.size * (self == .hero ? 1.15 : 1.4) - font.lineHeight, 0)
    }
}

private struct MemoryTextStyle: ViewModifier {
    let look: MemoryFont
    let ink: DesignColor

    func body(content: Content) -> some View {
        content
            .font(Font(look.font))
            .tracking(look.tracking)
            .lineSpacing(look.extraLine)
            .foregroundColor(ConstructTheme.design(ink))
            // Half of the line's extra space is above the first line and half under the last, as in the design.
            .padding(.vertical, look.extraLine / 2)
    }
}

extension View {
    /// A text of the Memory pages, in the size, weight, line and colour of the design.
    func memoryText(_ look: MemoryFont, _ ink: DesignColor = .ink) -> some View {
        modifier(MemoryTextStyle(look: look, ink: ink))
    }
}
