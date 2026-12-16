import ConstructShared
import SwiftUI
import UIKit

/// The iPhone theme. The colours come from the tokens both apps share and follow the light or dark
/// appearance of the phone. The text sizes, radii and control sizes below are the agreed base look of
/// the phone apps. The navigation bar and the tab bar keep the heights the system gives them, and the tab bar keeps
/// the system's own look too.
enum ConstructTheme {
    /// A shared colour role, in the light or the dark values depending on the appearance.
    static func color(_ role: ColorRole) -> Color {
        Color(uiColor: UIColor { traits in
            argb(from: traits.userInterfaceStyle == .dark ? Colors.shared.dark : Colors.shared.light, role)
        })
    }

    /// The colour a shared role has in one theme, as a UIKit colour.
    static func argb(from roles: [ColorRole: KotlinLong], _ role: ColorRole) -> UIColor {
        guard let number = roles[role]?.int64Value else {
            return .magenta // A role missing from the tokens; a test makes sure none is.
        }
        return UIColor(
            red: CGFloat((number >> 16) & 0xFF) / 255,
            green: CGFloat((number >> 8) & 0xFF) / 255,
            blue: CGFloat(number & 0xFF) / 255,
            alpha: CGFloat((number >> 24) & 0xFF) / 255
        )
    }

    /// Paints the navigation bar as the design does, in both appearances: no title is drawn, and the bar is the page's
    /// own background at the top of a page and a blurred bar with a hairline once the page scrolls under it. A bar
    /// holds a back button or actions, and the title stays for VoiceOver. Its height and the selected state stay the
    /// system's. The tab bar is not painted: it is the system's own bar.
    static func styleNavigationBar() {
        let hidden: [NSAttributedString.Key: Any] = [.foregroundColor: UIColor.clear]
        let scrolled = UINavigationBarAppearance()
        scrolled.configureWithDefaultBackground()
        scrolled.shadowColor = UIColor(color(.border))
        scrolled.titleTextAttributes = hidden
        scrolled.largeTitleTextAttributes = hidden
        let top = UINavigationBarAppearance()
        top.configureWithTransparentBackground()
        top.titleTextAttributes = hidden
        top.largeTitleTextAttributes = hidden
        UINavigationBar.appearance().standardAppearance = scrolled
        UINavigationBar.appearance().scrollEdgeAppearance = top
    }

    enum TextSize {
        static let body: CGFloat = 16
        static let secondary: CGFloat = 14
        static let caption: CGFloat = 12
        /// The smallest text: the badge on a card and the label of a box in it.
        static let micro: CGFloat = 11
        /// When a thing of a list last changed.
        static let age: CGFloat = 12.5
        /// The initials in the round mark of a person.
        static let mark: CGFloat = 10
        /// The title of an empty list.
        static let lead: CGFloat = 17
        static let section: CGFloat = 20
        static let heading: CGFloat = 22
        /// The greeting of a new chat.
        static let greeting: CGFloat = 26
        /// The one big number of a widget.
        static let display: CGFloat = 34
    }

    enum Radius {
        static let small: CGFloat = 8
        static let medium: CGFloat = 12
        static let large: CGFloat = 16
        /// A control that is a full pill at the height of a touch target.
        static let pill: CGFloat = 22
    }

    enum ControlSize {
        /// The smallest area a tap may land on.
        static let touch: CGFloat = 44
        static let icon: CGFloat = 24
        static let smallIcon: CGFloat = 16
        static let sendIcon: CGFloat = 20
        static let composerButton: CGFloat = 36
        static let composer: CGFloat = 52
        static let stroke: CGFloat = 1
        static let focusStroke: CGFloat = 2
        static let bubbleWidth: CGFloat = 0.82
        static let rowGap: CGFloat = 2
        /// The icon in the middle of an empty page.
        static let iconLarge: CGFloat = 40
        /// The mark above the greeting of a new chat.
        static let logo: CGFloat = 72
        /// The dot beside a status word.
        static let dot: CGFloat = 8
        /// The bar of the first copy.
        static let bar: CGFloat = 8
        /// The tile that leads a row of the design.
        static let tile: CGFloat = 32
        /// A chip of the kinds of a page.
        static let chip: CGFloat = 32
        /// The most height the screenshot of the feedback sheet takes.
        static let feedbackPreview: CGFloat = 260
        /// The space between the words and the count of a chip.
        static let chipGap: CGFloat = 6
        /// The search box of a page.
        static let search: CGFloat = 38
        /// The side padding of the small badge of a card.
        static let badgeCompactSide: CGFloat = 7
        /// The round mark of a person on a card, the ring round it and how far each mark covers the one before.
        static let person: CGFloat = 26
        static let personRing: CGFloat = 2
        static let personOverlap: CGFloat = 6
        /// The round mark of a tool on a card, and the one that leads a row of the tools a thing was learned from.
        static let toolMark: CGFloat = 16
        static let toolLead: CGFloat = 32
        /// The letter of a tool's mark, as a part of the mark.
        static let toolLetter: CGFloat = 0.56
        /// The lead of a thing's page, the small one of a row that names a thing, and the icon of a card's head.
        static let thingLead: CGFloat = 36
        static let thingLeadSmall: CGFloat = 28
        static let cardIcon: CGFloat = 18
        /// A segment of a segmented control.
        static let segment: CGFloat = 34
        /// The width of the small Day and Week switch beside a period.
        static let spanSwitch: CGFloat = 112
        /// The width of a step arrow beside a period; its height stays a touch target.
        static let step: CGFloat = 32
    }

    /// The cards of a list: the space inside one, between its parts and between two.
    enum Card {
        static let padding: CGFloat = 14
        static let gap: CGFloat = 6
        static let stack: CGFloat = 10
    }

    /// The bars of the Dashboard page.
    enum Chart {
        /// The height of the tallest bar.
        static let height: CGFloat = 120
        /// The widest a bar gets: a page that counts one day has one bar.
        static let barWidth: CGFloat = 44
        /// What a day with no time keeps of a bar, so the day is still seen.
        static let baseline: CGFloat = 2
        /// The bar that shows a share of the time in a table.
        static let share: CGFloat = 6
        /// The widest the share bar of a table row is.
        static let shareWidth: CGFloat = 96
        /// The stacked bar that splits a total, the gap between its parts and the least a part shows.
        static let stack: CGFloat = 14
        static let stackGap: CGFloat = 2
        static let stackPart: CGFloat = 3
    }

    /// The loading line of a web page, along the bottom of the address bar, and the look of a control that has
    /// nothing to do.
    enum Loading {
        static let height: CGFloat = 3
        /// The share of the line shown as soon as a page starts, so a start is seen before the first progress.
        static let firstShare: CGFloat = 0.1
        static let step: Double = 0.2
        static let dimmed: Double = 0.45
        /// The opacity of the tint behind an icon.
        static let soft: Double = 0.16
        /// The opacity of the count on a chip.
        static let count: Double = 0.6
    }

    /// The spacing steps of the shared tokens, in points.
    enum Space {
        static let none: CGFloat = 0
        static let extraSmall = CGFloat(Spacing.shared.XS)
        static let small = CGFloat(Spacing.shared.S)
        static let medium = CGFloat(Spacing.shared.M)
        static let large = CGFloat(Spacing.shared.L)
        static let extraLarge = CGFloat(Spacing.shared.XL)
        static let extraExtraLarge = CGFloat(Spacing.shared.XXL)
    }
}
