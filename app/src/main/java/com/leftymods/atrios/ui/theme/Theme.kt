package com.leftymods.atrios.ui.theme

import android.app.Activity
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalRippleConfiguration
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat

val OledBlack = Color(0xFF000000)
val OledCard = Color(0xFF141416)
val OledCardHigh = Color(0xFF1E1E22)

// Official Yandex Music dark theme tokens extracted from desktop client CSS:
// --ym-background-color-primary-enabled-basic: #000000
// --ym-background-color-primary-enabled-content: #121212
// --ym-background-color-primary-enabled-popover: #1a1a1a
// --ym-controls-color-primary-default-enabled: #ffff00
val YmSurfaceContent = Color(0xFF121212)
val YmSurfacePopover = Color(0xFF1A1A1A)
val YmOutline = Color(0xFF333333)

enum class SurfaceMode(val id: String, val label: String) {
    DARK("dark", "Тёмная"),
    LIGHT("light", "Светлая"),
    OLED("oled", "OLED");

    companion object {
        fun fromId(id: String?): SurfaceMode = entries.firstOrNull { it.id == id } ?: DARK
    }
}

val LocalSurfaceMode = staticCompositionLocalOf { SurfaceMode.DARK }

data class AppPalette(
    val id: String,
    val label: String,
    val accent: Color,
    val onAccent: Color,
    val aura1: Color,
    val aura2: Color,
    val aura3: Color,
    val surfaceBg: Color = Color(0xFF1B1D24),
    val cardBg: Color = Color(0xFF232530),
    val cardHighBg: Color = Color(0xFF2C2F3D),
    val borderCol: Color = Color(0xFF2E3140),
    val isYandexOriginal: Boolean = false,
    val isOled: Boolean = false
) {
    fun withSurfaceMode(mode: SurfaceMode): AppPalette = when (mode) {
        SurfaceMode.DARK -> copy(isOled = false)
        SurfaceMode.OLED -> copy(
            surfaceBg = Color(0xFF000000),
            cardBg = Color(0xFF101015),
            cardHighBg = Color(0xFF191922),
            borderCol = Color(0xFF23232E),
            isOled = true
        )
        SurfaceMode.LIGHT -> copy(
            surfaceBg = Color(0xFFF3F4F8),
            cardBg = Color(0xFFFFFFFF),
            cardHighBg = Color(0xFFEAEDF4),
            borderCol = Color(0xFFD5DAE6),
            isOled = false
        )
    }
    companion object {
        val STATION_SLATE = AppPalette(
            id = "station_slate",
            label = "Станция Тёмная",
            accent = Color(0xFF7A5AF8),
            onAccent = Color.White,
            aura1 = Color(0xFF7A5AF8),
            aura2 = Color(0xFF4F8BFF),
            aura3 = Color(0xFFB388FF),
            surfaceBg = Color(0xFF1B1D24),
            cardBg = Color(0xFF232530),
            cardHighBg = Color(0xFF2C2F3D),
            borderCol = Color(0xFF2E3140)
        )
        val OLED_PURE = AppPalette(
            id = "oled_pure",
            label = "OLED Чёрная",
            accent = Color(0xFF7A5AF8),
            onAccent = Color.White,
            aura1 = Color(0xFF00E5FF),
            aura2 = Color(0xFF7A5AF8),
            aura3 = Color(0xFFFF2E7A),
            surfaceBg = Color(0xFF09090C),
            cardBg = Color(0xFF111116),
            cardHighBg = Color(0xFF191920),
            borderCol = Color(0xFF23232C),
            isOled = true
        )
        val YANDEX_ORIGINAL = AppPalette(
            id = "yandex_original",
            label = "Яндекс Музыка (Оригинал)",
            accent = Color(0xFFFFFF00),
            onAccent = Color(0xFF000000),
            aura1 = Color(0xFFFFD400),
            aura2 = Color(0xFFFF5500),
            aura3 = Color(0xFFFF2478),
            surfaceBg = YmSurfaceContent,
            cardBg = YmSurfacePopover,
            cardHighBg = Color(0xFF242424),
            borderCol = YmOutline,
            isYandexOriginal = true
        )
        val YANDEX = AppPalette(
            "yandex", "Яндекс Жёлтый",
            Color(0xFFFFEE00), Color(0xFF0D0D0D),
            Color(0xFFFFD800), Color(0xFFFF3D00), Color(0xFFFF1C96)
        )
        val CYAN = AppPalette(
            "cyan", "Неон Циан",
            Color(0xFF00E5FF), Color(0xFF001F26),
            Color(0xFF00E5FF), Color(0xFF2979FF), Color(0xFFB388FF)
        )
        val VIOLET = AppPalette(
            "violet", "Кибер Фиолет",
            Color(0xFFB388FF), Color(0xFF1A0047),
            Color(0xFF9C4DFF), Color(0xFFFF1F8E), Color(0xFF448AFF)
        )
        val EMERALD = AppPalette(
            "emerald", "Изумруд",
            Color(0xFF00E676), Color(0xFF002611),
            Color(0xFF00E676), Color(0xFF00BFA5), Color(0xFF64FFDA)
        )
        val CRIMSON = AppPalette(
            "crimson", "Малиновый",
            Color(0xFFFF2E7A), Color(0xFFFFFFFF),
            Color(0xFFFF2E7A), Color(0xFFFF6D00), Color(0xFFFFD600)
        )

        val entries: List<AppPalette> = listOf(
            STATION_SLATE,
            YANDEX_ORIGINAL,
            YANDEX,
            CYAN,
            VIOLET,
            EMERALD,
            CRIMSON
        )

        fun custom(accentArgb: Int, secondaryArgb: Int): AppPalette {
            val acc = Color(accentArgb)
            val sec = Color(secondaryArgb)
            val onAcc = if (acc.luminance() > 0.45f) Color(0xFF000000) else Color(0xFFFFFFFF)
            val mid = Color(
                red = (acc.red * 0.55f + sec.red * 0.45f).coerceIn(0f, 1f),
                green = (acc.green * 0.55f + sec.green * 0.45f).coerceIn(0f, 1f),
                blue = (acc.blue * 0.55f + sec.blue * 0.45f).coerceIn(0f, 1f),
                alpha = 1f
            )
            return AppPalette(
                id = "custom",
                label = "Своя тема",
                accent = acc,
                onAccent = onAcc,
                aura1 = acc,
                aura2 = sec,
                aura3 = mid
            )
        }

        fun fromId(id: String?, customAccentArgb: Int = 0xFF00E5FF.toInt(), customSecondaryArgb: Int = 0xFFFF2E7A.toInt()): AppPalette {
            if (id == "custom") return custom(customAccentArgb, customSecondaryArgb)
            if (id == "oled_pure") return STATION_SLATE
            return entries.firstOrNull { it.id == id } ?: YANDEX_ORIGINAL
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AtriOSTheme(
    palette: AppPalette = AppPalette.YANDEX_ORIGINAL,
    surfaceMode: SurfaceMode = SurfaceMode.DARK,
    content: @Composable () -> Unit
) {
    val isYm = palette.isYandexOriginal
    val colors = when (surfaceMode) {
        SurfaceMode.LIGHT -> lightColorScheme(
            primary = palette.accent,
            onPrimary = palette.onAccent,
            primaryContainer = palette.accent.copy(alpha = 0.14f),
            onPrimaryContainer = Color(0xFF14151B),
            secondary = palette.aura3,
            onSecondary = Color.White,
            secondaryContainer = palette.aura3.copy(alpha = 0.14f),
            onSecondaryContainer = Color(0xFF14151B),
            tertiary = palette.aura2,
            onTertiary = Color.White,
            background = Color(0xFFF3F4F8),
            onBackground = Color(0xFF14151B),
            surface = Color(0xFFFFFFFF),
            onSurface = Color(0xFF14151B),
            surfaceVariant = Color(0xFFE9ECF3),
            onSurfaceVariant = Color(0xFF5D6272),
            surfaceContainerLowest = Color(0xFFFFFFFF),
            surfaceContainerLow = Color(0xFFEFF1F7),
            surfaceContainer = Color(0xFFF3F4F8),
            surfaceContainerHigh = Color(0xFFE2E6F0),
            surfaceContainerHighest = Color(0xFFD6DBE8),
            outline = Color(0xFFD2D6E2),
            outlineVariant = Color(0xFFD2D6E2)
        )
        SurfaceMode.OLED -> darkColorScheme(
            primary = palette.accent,
            onPrimary = palette.onAccent,
            primaryContainer = if (isYm) Color(0xFF262610) else palette.accent.copy(alpha = 0.18f),
            onPrimaryContainer = palette.accent,
            secondary = palette.aura3,
            onSecondary = Color.White,
            secondaryContainer = palette.aura3.copy(alpha = 0.18f),
            onSecondaryContainer = Color.White,
            tertiary = palette.aura2,
            onTertiary = Color.White,
            background = OledBlack,
            onBackground = if (isYm) Color(0xFFE6E6E6) else Color(0xFFF3F4F8),
            surface = Color(0xFF08080B),
            onSurface = if (isYm) Color(0xFFE6E6E6) else Color(0xFFF3F4F8),
            surfaceVariant = Color(0xFF111116),
            onSurfaceVariant = if (isYm) Color(0x80FFFFFF) else Color(0xFF8B90A0),
            surfaceContainerLowest = OledBlack,
            surfaceContainerLow = Color(0xFF0E0E13),
            surfaceContainer = Color(0xFF08080B),
            surfaceContainerHigh = Color(0xFF191920),
            surfaceContainerHighest = Color(0xFF22222B),
            outline = Color(0xFF23232C),
            outlineVariant = Color(0xFF23232C)
        )
        SurfaceMode.DARK -> darkColorScheme(
            primary = palette.accent,
            onPrimary = palette.onAccent,
            primaryContainer = if (isYm) Color(0xFF262610) else palette.accent.copy(alpha = 0.18f),
            onPrimaryContainer = palette.accent,
            secondary = palette.aura3,
            onSecondary = Color.White,
            secondaryContainer = palette.aura3.copy(alpha = 0.18f),
            onSecondaryContainer = Color.White,
            tertiary = palette.aura2,
            onTertiary = Color.White,
            background = if (palette.isYandexOriginal) OledBlack else Color(0xFF13141A),
            onBackground = if (isYm) Color(0xFFE6E6E6) else Color(0xFFF3F4F8),
            surface = palette.surfaceBg,
            onSurface = if (isYm) Color(0xFFE6E6E6) else Color(0xFFF3F4F8),
            surfaceVariant = palette.cardBg,
            onSurfaceVariant = if (isYm) Color(0x80FFFFFF) else Color(0xFF8B90A0),
            surfaceContainerLowest = if (isYm) OledBlack else Color(0xFF0E0F14),
            surfaceContainerLow = if (isYm) Color(0xFF18181C) else palette.cardBg,
            surfaceContainer = palette.surfaceBg,
            surfaceContainerHigh = palette.cardHighBg,
            surfaceContainerHighest = if (isYm) Color(0xFF2E2E35) else Color(0xFF343745),
            outline = palette.borderCol,
            outlineVariant = palette.borderCol
        )
    }
    val isLight = surfaceMode == SurfaceMode.LIGHT
    val view = LocalView.current
    if (!view.isInEditMode) {
        SideEffect {
            val window = (view.context as? Activity)?.window
            if (window != null) {
                window.statusBarColor = Color.Transparent.toArgb()
                window.navigationBarColor = Color.Transparent.toArgb()
                val insetsController = WindowCompat.getInsetsController(window, view)
                insetsController.isAppearanceLightStatusBars = isLight
                insetsController.isAppearanceLightNavigationBars = isLight
            }
        }
    }
    MaterialTheme(
        colorScheme = colors
    ) {
        CompositionLocalProvider(
            LocalRippleConfiguration provides null,
            LocalSurfaceMode provides surfaceMode,
            content = content
        )
    }
}
