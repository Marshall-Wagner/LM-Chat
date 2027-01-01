package com.lmchat.mobile.ui

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

// The dark colors are those of the desktop app.
private val Dark = darkColorScheme(
    primary = Color(0xFF7BA2FF),
    onPrimary = Color(0xFF0B1A3D),
    primaryContainer = Color(0xFF2C55C4),
    onPrimaryContainer = Color.White,
    secondaryContainer = Color(0xFF2A3350),
    onSecondaryContainer = Color(0xFFE6E8EE),
    background = Color(0xFF0F1117),
    onBackground = Color(0xFFE6E8EE),
    surface = Color(0xFF0F1117),
    onSurface = Color(0xFFE6E8EE),
    surfaceVariant = Color(0xFF1F2330),
    onSurfaceVariant = Color(0xFF9AA1B2),
    surfaceContainerLowest = Color(0xFF0B0D12),
    surfaceContainerLow = Color(0xFF181B24),
    surfaceContainer = Color(0xFF181B24),
    surfaceContainerHigh = Color(0xFF1F2330),
    surfaceContainerHighest = Color(0xFF262B3A),
    outline = Color(0xFF565E75),
    outlineVariant = Color(0xFF2A2F3D),
    error = Color(0xFFFF8A97),
    onError = Color(0xFF3D0A12),
    errorContainer = Color(0xFF4A1C25),
    onErrorContainer = Color(0xFFFFDADF),
)

private val Light = lightColorScheme(
    primary = Color(0xFF2C55C4),
    onPrimary = Color.White,
    primaryContainer = Color(0xFF2C55C4),
    onPrimaryContainer = Color.White,
    secondaryContainer = Color(0xFFDCE5FF),
    onSecondaryContainer = Color(0xFF1A1D26),
    background = Color(0xFFF7F8FB),
    onBackground = Color(0xFF1A1D26),
    surface = Color(0xFFF7F8FB),
    onSurface = Color(0xFF1A1D26),
    surfaceVariant = Color(0xFFE7EAF2),
    onSurfaceVariant = Color(0xFF565D70),
    surfaceContainerLowest = Color.White,
    surfaceContainerLow = Color.White,
    surfaceContainer = Color.White,
    surfaceContainerHigh = Color(0xFFEEF0F6),
    surfaceContainerHighest = Color(0xFFE7EAF2),
    outline = Color(0xFF8A91A5),
    outlineVariant = Color(0xFFD5D9E4),
    error = Color(0xFFB3263A),
    errorContainer = Color(0xFFFFDADF),
    onErrorContainer = Color(0xFF41000B),
)

@Composable
fun LmChatTheme(content: @Composable () -> Unit) = MaterialTheme(colorScheme = if (isSystemInDarkTheme()) Dark else Light, content = content)
