import ConstructShared
import SwiftUI

/// The tools Construct learned a thing from, as small round marks with their first letters, most taught first.
struct ToolMarks: View {
    let tools: [String]

    var body: some View {
        if !tools.isEmpty {
            HStack(spacing: ConstructTheme.Space.extraSmall) {
                ForEach(tools, id: \.self) { ToolMark(tool: $0, size: ConstructTheme.ControlSize.toolMark) }
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(ToolMark.readFrom(tools))
        }
    }
}

/// One tool as a round mark with its first letter, in the colour of its name, as Android colours it.
struct ToolMark: View {
    let tool: String
    let size: CGFloat

    /// The letter of a tool: its first, as a capital.
    static func letter(_ tool: String) -> String {
        tool.first.map { String($0).uppercased() } ?? ""
    }

    static func readFrom(_ tools: [String]) -> String {
        "Read from " + tools.joined(separator: ", ")
    }

    var body: some View {
        Text(Self.letter(tool))
            .font(.system(size: size * ConstructTheme.ControlSize.toolLetter, weight: .bold))
            .foregroundColor(Color.white)
            .frame(width: size, height: size)
            .background(ConstructTheme.slice(Int(MemoryPeopleKt.shadeOf(name: tool))), in: Circle())
            .accessibilityHidden(true)
    }
}
