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

private val Light = lightColorScheme(
    primary = Color(0xFF4F46E5), onPrimary = Color.White,
    secondary = Color(0xFF0D9488), onSecondary = Color.White,
    background = Color(0xFFF7F8FB), onBackground = Color(0xFF11131C),
    surface = Color.White, onSurface = Color(0xFF11131C),
    surfaceVariant = Color(0xFFEEF0F6), onSurfaceVariant = Color(0xFF566074),
    outline = Color(0xFFDDE1EC), error = Snap.Rec,
)
private val Dark = darkColorScheme(
    primary = Color(0xFF8B93FF), onPrimary = Color(0xFF0B0D14),
    secondary = Color(0xFF2DD4BF), onSecondary = Color(0xFF0B0D14),
    background = Color(0xFF0B0D14), onBackground = Color(0xFFEEF0F7),
    surface = Color(0xFF141824), onSurface = Color(0xFFEEF0F7),
    surfaceVariant = Color(0xFF1B2030), onSurfaceVariant = Color(0xFF9AA3B8),
    outline = Color(0xFF262C3F), error = Snap.Rec,
)

/** Dynamic colour is deliberately off: the accent is SnapEye's own. */
@Composable
fun SnapEyeTheme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = if (dark) Dark else Light, content = content)
}
