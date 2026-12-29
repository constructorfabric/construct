import ConstructShared
import SwiftUI

/// What a new chat shows above its message box: the mark, the day and a greeting for the time of the day. The
/// greeting has the first name of the copied profile, and only the time of the day when the profile has none. The
/// notice about the sync is at its top, as on every first screen of a page.
struct ChatWelcomeScreen: View {
    let name: String
    var now = Date.now

    var body: some View {
        ScrollView {
            VStack(spacing: ConstructTheme.Space.none) {
                SyncNoticeRow()
                VStack(spacing: ConstructTheme.Space.small) {
                    Image("LogoMark")
                        .resizable()
                        .scaledToFit()
                        .frame(width: ConstructTheme.ControlSize.logo, height: ConstructTheme.ControlSize.logo)
                        .padding(.bottom, ConstructTheme.Space.small)
                        .accessibilityHidden(true)
                    Text(ChatDays.dayLine(now))
                        .font(.system(size: ConstructTheme.TextSize.secondary))
                        .foregroundStyle(ConstructTheme.color(.mutedForeground))
                    Text(greeting)
                        .font(.system(size: ConstructTheme.TextSize.greeting, weight: .bold))
                        .foregroundStyle(ConstructTheme.color(.foreground))
                        .multilineTextAlignment(.center)
                        .accessibilityAddTraits(.isHeader)
                        .accessibilityIdentifier("chat-greeting")
                }
                .frame(maxWidth: .infinity)
                .padding(.horizontal, ConstructTheme.Space.large)
                // Room for the notice that comes and goes over the top of the page, so that it does not hide the logo.
                .padding(.top, ConstructTheme.ControlSize.touch + ConstructTheme.Space.large)
            }
        }
        .scrollDismissesKeyboard(.interactively)
        .syncNoticeLabel()
    }

    private var greeting: String {
        ChatGreetingKt.greeting(hour: Int32(Calendar.current.component(.hour, from: now)), name: name)
    }
}
