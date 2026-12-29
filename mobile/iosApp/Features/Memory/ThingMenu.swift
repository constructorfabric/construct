import SwiftUI

/// The menu of a thing, up from the foot of the screen: its name and what the person can do with it. The page only
/// reads, so that is one thing. The sheet is as tall as what it holds.
struct ThingMenu: View {
    let name: String
    let ask: () -> Void
    @State private var height = MemorySize.menuHeight

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.none) {
            Capsule()
                .fill(ConstructTheme.design(.line))
                .frame(width: MemorySize.grabberWidth, height: MemorySize.grabberHeight)
                .frame(maxWidth: .infinity)
                .padding(.top, ConstructTheme.Space.small)
                .accessibilityHidden(true)
            Text(name)
                .memoryText(.menu)
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, MemorySize.menuSide)
                .padding(.top, MemorySize.cards)
                .padding(.bottom, MemorySize.card)
                .accessibilityAddTraits(.isHeader)
            Button(action: ask) {
                HStack(spacing: ConstructTheme.Space.medium) {
                    FeatureIcon("MemorySparkles", size: MemorySize.menuIcon)
                        .foregroundColor(ConstructTheme.design(.ink2))
                    Text(ThingPageText.ask).memoryText(.name)
                }
                .padding(.horizontal, MemorySize.menuSide)
                .frame(maxWidth: .infinity, minHeight: MemorySize.menuRow, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("thing-menu-ask")
        }
        .padding(.bottom, ConstructTheme.Space.medium)
        .background(GeometryReader { box in
            Color.clear
                .onAppear { height = box.size.height }
                .onChange(of: box.size.height) { height = $0 }
        })
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .modifier(MenuSurface())
        .presentationDetents([.height(height)])
        .presentationDragIndicator(.hidden)
    }
}

/// The colour and the corners of the menu, where the system lets a sheet have its own.
private struct MenuSurface: ViewModifier {
    func body(content: Content) -> some View {
        if #available(iOS 16.4, *) {
            content
                .presentationBackground(ConstructTheme.design(.surface))
                .presentationCornerRadius(MemorySize.menuRadius)
        } else {
            content.background(ConstructTheme.design(.surface))
        }
    }
}
