package cf.construct.mobile.core.designsystem

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/**
 * The colours of the Construct Mobile design that Material's scheme has no role for: the soft backgrounds of
 * badges and alerts, their text colours, the second surface, and the category and chart colours.
 */
data class DesignColors(
    val surface2: Color,
    val primarySoft: Color,
    val primaryText: Color,
    val dangerSoft: Color,
    val dangerText: Color,
    val warning: Color,
    val warningSoft: Color,
    val warningText: Color,
    val success: Color,
    val successSoft: Color,
    val successText: Color,
    val infoSoft: Color,
    val infoText: Color,
    val danger: Color,
    val track: Color,
    val scrim: Color,
    val catBlue: Color,
    val catPurple: Color,
    val catTeal: Color,
    val catBrown: Color,
    /** The colours of the slices of a time chart, in order; [other] is "No ticket". */
    val chart: List<Color>,
    val other: Color,
)

private val chartColors =
    listOf(
        Color(0xFF4E79A7),
        Color(0xFFB07AA1),
        Color(0xFF499894),
        Color(0xFF9C755F),
        Color(0xFFF28E2B),
        Color(0xFFE15759),
        Color(0xFF59A14F),
        Color(0xFF76B7B2),
        Color(0xFFEDC948),
    )

private val lightColors =
    DesignColors(
        surface2 = Color(0xFFF8FAFC),
        primarySoft = Color(0xFFDFEBFB),
        primaryText = Color(0xFF0065E3),
        dangerSoft = Color(0xFFFFE4E9),
        dangerText = Color(0xFFBE123C),
        warning = Color(0xFFF59E0B),
        warningSoft = Color(0xFFFEF3C7),
        warningText = Color(0xFFA16207),
        success = Color(0xFF059669),
        successSoft = Color(0xFFD1FAE5),
        successText = Color(0xFF047857),
        infoSoft = Color(0xFFDBEAFE),
        infoText = Color(0xFF1D4ED8),
        danger = Color(0xFFE11D48),
        track = Color(0xFFEEF2F7),
        scrim = Color(0x610F172A),
        catBlue = Color(0xFF4E79A7),
        catPurple = Color(0xFFB07AA1),
        catTeal = Color(0xFF499894),
        catBrown = Color(0xFF9C755F),
        chart = chartColors,
        other = Color(0xFF94A3B8),
    )

private val darkColors =
    DesignColors(
        surface2 = Color(0xFF131C2E),
        primarySoft = Color(0xFF123B73),
        primaryText = Color(0xFF5EA2FF),
        dangerSoft = Color(0xFF4A2A3A),
        dangerText = Color(0xFFFDA4AF),
        warning = Color(0xFFF6C453),
        warningSoft = Color(0xFF45402F),
        warningText = Color(0xFFFCD34D),
        success = Color(0xFF34D399),
        successSoft = Color(0xFF1F4A44),
        successText = Color(0xFF6EE7B7),
        infoSoft = Color(0xFF263E63),
        infoText = Color(0xFF93C5FD),
        danger = Color(0xFFFB7185),
        track = Color(0xFF1E293B),
        scrim = Color(0x8C000000),
        catBlue = Color(0xFF4E79A7),
        catPurple = Color(0xFFB07AA1),
        catTeal = Color(0xFF499894),
        catBrown = Color(0xFF9C755F),
        chart = chartColors,
        other = Color(0xFF64748B),
    )

val LocalDesignColors = staticCompositionLocalOf { lightColors }

/** Gives the design colours of the light or the dark theme to [content]. */
@Composable
fun ProvideDesignColors(
    dark: Boolean,
    content: @Composable () -> Unit,
) {
    CompositionLocalProvider(
        LocalDesignColors provides if (dark) darkColors else lightColors,
        content = content,
    )
}
