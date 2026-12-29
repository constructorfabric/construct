package cf.construct.mobile.feature.memory

/** The colour the design gives each tool it knows, as 0xRRGGBB, by the tool's name with "-" for its spaces. */
@Suppress("MagicNumber") // Each number is named by its tool.
private val toolColors: Map<String, Int> =
    mapOf(
        "claude-code" to 0xD97757,
        "claude" to 0xD97757,
        "claude-app" to 0xD97757,
        "codex" to 0x111827,
        "chatgpt" to 0x10A37F,
        "vs-code" to 0x007ACC,
        "outlook" to 0x0F6CBD,
        "zulip" to 0x6492FE,
        "ms-teams" to 0x5B5FC7,
        "zoom" to 0x0B5CFF,
        "youtrack" to 0x7B3FE4,
        "ms-office" to 0xD83B01,
        "ms-powerpoint" to 0xC43E1C,
        "ms-excel" to 0x107C41,
        "chrome" to 0x1A73E8,
        "safari" to 0x0A84FF,
        "telegram" to 0x229ED9,
        "whatsapp" to 0x25D366,
    )

/** The colour of the mark of any other tool: the design's quiet grey. */
private const val OTHER_TOOL = 0x64748B

/** The colour of the round mark of [tool], as 0xRRGGBB. Public so that the iPhone colours a tool as Android does. */
fun toolColorOf(tool: String): Int = toolColors[tool.trim().lowercase().replace(' ', '-')] ?: OTHER_TOOL
