import SwiftUI

/// A coloured note with a line of text, and under it a line that says more.
struct DesignAlert: View {
    let text: String
    var tone = DesignTone.info
    var detail: String?
    /// The person's own words the alert is about, between its text and the detail.
    var words: String?

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.ControlSize.rowGap) {
            Text(text)
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .foregroundColor(tone.ink)
            if let words, !words.isEmpty {
                Text(words)
                    .font(.system(size: ConstructTheme.TextSize.body))
                    .foregroundColor(ConstructTheme.color(.foreground))
            }
            if let detail, !detail.isEmpty {
                Text(detail)
                    .font(.system(size: ConstructTheme.TextSize.caption))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(ConstructTheme.Space.medium)
        .background(tone.fill, in: RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium))
    }
}
