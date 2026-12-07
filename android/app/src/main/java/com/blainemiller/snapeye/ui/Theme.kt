package com.blainemiller.snapeye.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color

/** The tokens of docs/assets/site.css (indigo to teal), so the app and the site read as one. */
object Snap {
    val Rec = Color(0xFFE5484D)
    val Ok = Color(0xFF1F9D6B)
    val gradient = Brush.linearGradient(listOf(Color(0xFF4F46E5), Color(0xFF0D9488)))
}

// Every role is set: whatever is left to Material comes out in its stock lavender.
private val Light = lightColorScheme(
    primary = Color(0xFF4F46E5), onPrimary = Color.White,
    primaryContainer = Color(0xFFE4E3FB), onPrimaryContainer = Color(0xFF1E1A6B), inversePrimary = Color(0xFF8B93FF),
    secondary = Color(0xFF0D9488), onSecondary = Color.White,
    secondaryContainer = Color(0xFFE1E5F0), onSecondaryContainer = Color(0xFF11131C),
    tertiary = Color(0xFF0D9488), onTertiary = Color.White, tertiaryContainer = Color(0xFFD5F0EC), onTertiaryContainer = Color(0xFF06433D),
    background = Color(0xFFF7F8FB), onBackground = Color(0xFF11131C),
    surface = Color.White, onSurface = Color(0xFF11131C),
    surfaceVariant = Color(0xFFEEF0F6), onSurfaceVariant = Color(0xFF566074), surfaceTint = Color(0xFF4F46E5),
    surfaceBright = Color.White, surfaceDim = Color(0xFFEEF0F6),
    surfaceContainerLowest = Color.White, surfaceContainerLow = Color.White, surfaceContainer = Color(0xFFFFFFFF),
    surfaceContainerHigh = Color(0xFFF1F2F8), surfaceContainerHighest = Color(0xFFEEF0F6),
    inverseSurface = Color(0xFF1B2030), inverseOnSurface = Color(0xFFEEF0F7),
    outline = Color(0xFFDDE1EC), outlineVariant = Color(0xFFE6E9F2), error = Snap.Rec,
)
private val Dark = darkColorScheme(
    primary = Color(0xFF8B93FF), onPrimary = Color(0xFF0B0D14),
    primaryContainer = Color(0xFF2A2E6A), onPrimaryContainer = Color(0xFFE4E3FB), inversePrimary = Color(0xFF4F46E5),
    secondary = Color(0xFF2DD4BF), onSecondary = Color(0xFF0B0D14),
    secondaryContainer = Color(0xFF232A3D), onSecondaryContainer = Color(0xFFEEF0F7),
    tertiary = Color(0xFF2DD4BF), onTertiary = Color(0xFF0B0D14), tertiaryContainer = Color(0xFF0F3D3A), onTertiaryContainer = Color(0xFFD5F0EC),
    background = Color(0xFF0B0D14), onBackground = Color(0xFFEEF0F7),
    surface = Color(0xFF141824), onSurface = Color(0xFFEEF0F7),
    surfaceVariant = Color(0xFF1B2030), onSurfaceVariant = Color(0xFF9AA3B8), surfaceTint = Color(0xFF8B93FF),
    surfaceBright = Color(0xFF262C3F), surfaceDim = Color(0xFF0B0D14),
    surfaceContainerLowest = Color(0xFF0B0D14), surfaceContainerLow = Color(0xFF11141F), surfaceContainer = Color(0xFF141824),
    surfaceContainerHigh = Color(0xFF1B2030), surfaceContainerHighest = Color(0xFF232A3D),
    inverseSurface = Color(0xFFEEF0F7), inverseOnSurface = Color(0xFF11131C),
    outline = Color(0xFF262C3F), outlineVariant = Color(0xFF262C3F), error = Snap.Rec,
)

/** Dynamic colour is deliberately off: the accent is SnapEye's own. */
@Composable
fun SnapEyeTheme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = if (dark) Dark else Light, content = content)
}
