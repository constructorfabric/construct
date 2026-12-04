package cf.construct.mobile.android

import androidx.compose.ui.graphics.Color
import cf.construct.mobile.core.designsystem.ColorRole
import cf.construct.mobile.core.designsystem.Colors
import kotlin.test.Test
import kotlin.test.assertEquals

class ConstructThemeTest {
    @Test
    fun theLightSchemeTakesEverySlotFromTheLightTokens() {
        assertEquals(expected(Colors.light, dark = false), slots(colorSchemeOf(dark = false)))
    }

    @Test
    fun theDarkSchemeTakesEverySlotFromTheDarkTokens() {
        assertEquals(expected(Colors.dark, dark = true), slots(colorSchemeOf(dark = true)))
    }

    private fun slots(scheme: androidx.compose.material3.ColorScheme) =
        mapOf(
            "primary" to scheme.primary,
            "onPrimary" to scheme.onPrimary,
            "secondary" to scheme.secondary,
            "onSecondary" to scheme.onSecondary,
            "background" to scheme.background,
            "onBackground" to scheme.onBackground,
            "secondaryContainer" to scheme.secondaryContainer,
            "onSecondaryContainer" to scheme.onSecondaryContainer,
            "surface" to scheme.surface,
            "onSurface" to scheme.onSurface,
            "surfaceVariant" to scheme.surfaceVariant,
            "onSurfaceVariant" to scheme.onSurfaceVariant,
            "error" to scheme.error,
            "onError" to scheme.onError,
            "outline" to scheme.outline,
            "outlineVariant" to scheme.outlineVariant,
        )

    // The design of the phone apps sets five slots by itself: the cards are a step lighter than the page in the dark
    // theme, the quiet text and the lines have their own greys, and the picked part is a soft blue.
    private fun expected(
        roles: Map<ColorRole, Long>,
        dark: Boolean,
    ): Map<String, Color> {
        fun role(role: ColorRole) = Color(roles.getValue(role))
        return kit(roles) +
            if (dark) {
                mapOf(
                    "secondaryContainer" to Color(0xFF123B73),
                    "surface" to Color(0xFF172135),
                    "onSurface" to Color(0xFFCBD5E1),
                    "onSurfaceVariant" to Color(0xFF94A3B8),
                    "outlineVariant" to Color(0xFF2A3850),
                )
            } else {
                mapOf(
                    "secondaryContainer" to Color(0xFFDFEBFB),
                    "onSurface" to Color(0xFF334155),
                    "onSurfaceVariant" to Color(0xFF64748B),
                )
            }
    }

    private fun kit(roles: Map<ColorRole, Long>): Map<String, Color> {
        fun role(role: ColorRole) = Color(roles.getValue(role))
        return mapOf(
            "primary" to role(ColorRole.PRIMARY),
            "onPrimary" to role(ColorRole.PRIMARY_FOREGROUND),
            "secondary" to role(ColorRole.SECONDARY),
            "onSecondary" to role(ColorRole.SECONDARY_FOREGROUND),
            "background" to role(ColorRole.BACKGROUND),
            "onBackground" to role(ColorRole.FOREGROUND),
            "secondaryContainer" to role(ColorRole.SELECTION_SUBTLE),
            "onSecondaryContainer" to role(ColorRole.FOREGROUND),
            "surface" to role(ColorRole.SURFACE),
            "onSurface" to role(ColorRole.CARD_FOREGROUND),
            "surfaceVariant" to role(ColorRole.MUTED),
            "onSurfaceVariant" to role(ColorRole.MUTED_FOREGROUND),
            "error" to role(ColorRole.DESTRUCTIVE),
            "onError" to role(ColorRole.DESTRUCTIVE_FOREGROUND),
            "outline" to role(ColorRole.BORDER_STRONG),
            "outlineVariant" to role(ColorRole.BORDER),
        )
    }
}
