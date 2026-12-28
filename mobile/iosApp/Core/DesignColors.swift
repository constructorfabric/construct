import ConstructShared
import SwiftUI
import UIKit

/// The colours of the Construct Mobile design that the shared colour roles have no name for: the soft backgrounds of
/// badges and alerts, their text colours and the category colours.
/// The values are the ones Android's `DesignColors` holds, in light and dark.
enum DesignColor {
    case primarySoft, primaryText
    case dangerSoft, dangerText, danger
    case warning, warningSoft, warningText
    case success, successSoft, successText
    case infoSoft, infoText
    case track
    /// The second surface: a box set into a card.
    case surface2
    /// The surface of a card, its text from the strongest to the quietest, and the line round and in it.
    case surface, ink, ink2, quiet, line
    case catBlue, catPurple, catTeal, catBrown
    /// The slice of a time chart that has no ticket.
    case noTicket

    /// The light and the dark value, as 0xRRGGBB.
    fileprivate var values: (light: Int, dark: Int) {
        switch self {
        case .primarySoft: (0xDFEBFB, 0x123B73)
        case .primaryText: (0x0065E3, 0x5EA2FF)
        case .dangerSoft: (0xFFE4E9, 0x4A2A3A)
        case .dangerText: (0xBE123C, 0xFDA4AF)
        case .danger: (0xE11D48, 0xFB7185)
        case .warning: (0xF59E0B, 0xF6C453)
        case .warningSoft: (0xFEF3C7, 0x45402F)
        case .warningText: (0xA16207, 0xFCD34D)
        case .success: (0x059669, 0x34D399)
        case .successSoft: (0xD1FAE5, 0x1F4A44)
        case .successText: (0x047857, 0x6EE7B7)
        case .infoSoft: (0xDBEAFE, 0x263E63)
        case .infoText: (0x1D4ED8, 0x93C5FD)
        case .track: (0xEEF2F7, 0x1E293B)
        case .surface2: (0xF8FAFC, 0x131C2E)
        case .surface: (0xFFFFFF, 0x172135)
        case .ink: (0x0F172A, 0xF1F5F9)
        case .ink2: (0x334155, 0xCBD5E1)
        case .quiet: (0x64748B, 0x94A3B8)
        case .line: (0xE2E8F0, 0x2A3850)
        case .catBlue: (0x4E79A7, 0x4E79A7)
        case .catPurple: (0xB07AA1, 0xB07AA1)
        case .catTeal: (0x499894, 0x499894)
        case .catBrown: (0x9C755F, 0x9C755F)
        case .noTicket: (0x94A3B8, 0x64748B)
        }
    }
}

extension ConstructTheme {
    /// A colour of the design, following the light or dark appearance.
    static func design(_ role: DesignColor) -> Color {
        let values = role.values
        return Color(uiColor: UIColor { traits in
            rgb(traits.userInterfaceStyle == .dark ? values.dark : values.light)
        })
    }

    /// The colours of the slices of a time chart, in order, the same in both appearances: Android's
    /// `DesignColors.chart`.
    private static let slices = [
        0x4E79A7, 0xB07AA1, 0x499894, 0x9C755F, 0xF28E2B, 0xE15759, 0x59A14F, 0x76B7B2, 0xEDC948
    ]

    /// The colour of the slice at [index] of a time chart; it starts over after the last.
    static func slice(_ index: Int) -> Color {
        Color(uiColor: rgb(slices[index % slices.count]))
    }

    /// The colour the design gives a tool, the same in both appearances; both apps share the list.
    static func tool(_ name: String) -> Color {
        Color(uiColor: rgb(Int(ToolColorsKt.toolColorOf(tool: name))))
    }

    private static func rgb(_ number: Int) -> UIColor {
        UIColor(
            red: CGFloat((number >> 16) & 0xFF) / 255,
            green: CGFloat((number >> 8) & 0xFF) / 255,
            blue: CGFloat(number & 0xFF) / 255,
            alpha: 1
        )
    }
}
