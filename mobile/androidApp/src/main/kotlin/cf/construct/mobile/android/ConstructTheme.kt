package cf.construct.mobile.android

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import cf.construct.mobile.core.designsystem.ColorRole
import cf.construct.mobile.core.designsystem.Colors
import cf.construct.mobile.core.designsystem.ProvideDesignColors
import cf.construct.mobile.feature.settings.ThemeChoice

/*
 * The Android theme. The colours come from the tokens both apps share. The text sizes and the radii
 * below, and the control sizes in ControlSizes.kt, are the agreed base look of the phone apps. The
 * top bar and navigation bar keep the heights and title size Material gives them.
 */

internal val constructTypography =
    Typography(
        titleLarge = TextStyle(fontSize = 22.sp, lineHeight = 28.sp),
        bodyLarge = TextStyle(fontSize = 16.sp, lineHeight = 24.sp),
        bodyMedium = TextStyle(fontSize = 14.sp, lineHeight = 20.sp),
        labelMedium = TextStyle(fontSize = 12.sp, lineHeight = 16.sp),
    )

internal val constructShapes =
    Shapes(
        small = RoundedCornerShape(8.dp),
        medium = RoundedCornerShape(12.dp),
        large = RoundedCornerShape(16.dp),
        extraLarge = CircleShape,
    )

/** Maps the shared colour roles to the Material colour scheme. */
internal fun colorSchemeOf(dark: Boolean): ColorScheme {
    val roles = if (dark) Colors.dark else Colors.light

    fun role(role: ColorRole) = Color(roles.getValue(role))
    val scheme =
        if (dark) {
            androidx.compose.material3.darkColorScheme()
        } else {
            androidx.compose.material3
                .lightColorScheme()
        }
    return scheme.copy(
        primary = role(ColorRole.PRIMARY),
        onPrimary = role(ColorRole.PRIMARY_FOREGROUND),
        secondary = role(ColorRole.SECONDARY),
        onSecondary = role(ColorRole.SECONDARY_FOREGROUND),
        background = role(ColorRole.BACKGROUND),
        onBackground = role(ColorRole.FOREGROUND),
        secondaryContainer = if (dark) Color(0xFF123B73) else Color(0xFFDFEBFB),
        onSecondaryContainer = role(ColorRole.FOREGROUND),
        // The design's cards are a step lighter than the page in the dark theme, and its quiet text is lighter.
        surface = if (dark) Color(0xFF172135) else role(ColorRole.SURFACE),
        onSurface = if (dark) Color(0xFFCBD5E1) else Color(0xFF334155),
        surfaceVariant = role(ColorRole.MUTED),
        onSurfaceVariant = if (dark) Color(0xFF94A3B8) else Color(0xFF64748B),
        error = role(ColorRole.DESTRUCTIVE),
        onError = role(ColorRole.DESTRUCTIVE_FOREGROUND),
        outline = role(ColorRole.BORDER_STRONG),
        outlineVariant = if (dark) Color(0xFF2A3850) else role(ColorRole.BORDER),
    )
}

/** Follows the system light or dark theme unless the person chose one. */
@Composable
fun ConstructTheme(
    theme: ThemeChoice = ThemeChoice.SYSTEM,
    content: @Composable () -> Unit,
) {
    val dark =
        when (theme) {
            ThemeChoice.SYSTEM -> isSystemInDarkTheme()
            ThemeChoice.LIGHT -> false
            ThemeChoice.DARK -> true
        }
    ProvideDesignColors(dark) {
        MaterialTheme(
            colorScheme = colorSchemeOf(dark = dark),
            typography = constructTypography,
            shapes = constructShapes,
            content = content,
        )
    }
}
