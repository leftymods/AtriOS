package com.leftymods.atrios.ui.theme

import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

/** TypeUI-compliant semantic foundation tokens for AtriOS Control. */
object TypeUI {
    val SpaceXs = 4.dp
    val SpaceSm = 8.dp
    val SpaceMd = 16.dp
    val SpaceLg = 24.dp

    val RadiusSm = 12.dp
    val RadiusMd = 18.dp
    val RadiusLg = 24.dp
    val RadiusPill = 99.dp
    val RadiusCard = 20.dp
    val RadiusSheet = 24.dp

    val Hairline: Color
        @Composable get() = when (LocalSurfaceMode.current) {
            SurfaceMode.LIGHT -> Color.Black.copy(alpha = 0.08f)
            SurfaceMode.OLED -> Color.White.copy(alpha = 0.09f)
            SurfaceMode.DARK -> Color.White.copy(alpha = 0.07f)
        }

    val SurfaceBackdrop: Color
        @Composable get() = when (LocalSurfaceMode.current) {
            SurfaceMode.LIGHT -> Color(0xFFF3F4F8)
            SurfaceMode.OLED -> Color(0xFF000000)
            SurfaceMode.DARK -> Color(0xFF13141A)
        }

    val SurfaceElevated: Color
        @Composable get() = when (LocalSurfaceMode.current) {
            SurfaceMode.LIGHT -> Color(0xFFFFFFFF)
            SurfaceMode.OLED -> Color(0xFF08080B)
            SurfaceMode.DARK -> Color(0xFF1B1D24)
        }

    val SurfaceCard: Color
        @Composable get() = when (LocalSurfaceMode.current) {
            SurfaceMode.LIGHT -> Color(0xFFFFFFFF)
            SurfaceMode.OLED -> Color(0xFF101015)
            SurfaceMode.DARK -> Color(0xFF232530)
        }

    val SurfaceInteractive: Color
        @Composable get() = when (LocalSurfaceMode.current) {
            SurfaceMode.LIGHT -> Color(0xFFE9ECF3)
            SurfaceMode.OLED -> Color(0xFF16161D)
            SurfaceMode.DARK -> Color(0xFF252732)
        }

    val SurfaceCardPressed: Color
        @Composable get() = when (LocalSurfaceMode.current) {
            SurfaceMode.LIGHT -> Color(0xFFDDE2EE)
            SurfaceMode.OLED -> Color(0xFF1F1F28)
            SurfaceMode.DARK -> Color(0xFF2B2E3B)
        }

    val SwitchTrackOff: Color
        @Composable get() = when (LocalSurfaceMode.current) {
            SurfaceMode.LIGHT -> Color(0xFFD0D5E2)
            SurfaceMode.OLED -> Color(0xFF262632)
            SurfaceMode.DARK -> Color(0xFF343745)
        }

    val TextPrimary: Color
        @Composable get() = when (LocalSurfaceMode.current) {
            SurfaceMode.LIGHT -> Color(0xFF14151B)
            SurfaceMode.OLED, SurfaceMode.DARK -> Color(0xFFF3F4F8)
        }

    val TextSecondary: Color
        @Composable get() = when (LocalSurfaceMode.current) {
            SurfaceMode.LIGHT -> Color(0xFF5D6272)
            SurfaceMode.OLED, SurfaceMode.DARK -> Color(0xFF8B90A0)
        }

    val TextChevron: Color
        @Composable get() = when (LocalSurfaceMode.current) {
            SurfaceMode.LIGHT -> Color(0xFF7B8094)
            SurfaceMode.OLED, SurfaceMode.DARK -> Color(0xFF727686)
        }

    val Destructive = Color(0xFFEF6565)
    val Success = Color(0xFF4ADE80)
    val Warning = Color(0xFFFBBF24)

    const val MotionFastMs = 180
    const val MotionMediumMs = 260
}
