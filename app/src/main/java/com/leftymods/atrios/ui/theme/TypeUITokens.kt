package com.leftymods.atrios.ui.theme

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

    val Hairline = Color.White.copy(alpha = 0.07f)
    val SurfaceBackdrop = Color(0xFF13141A)
    val SurfaceElevated = Color(0xFF1B1D24)
    val SurfaceCard = Color(0xFF232530)
    val SurfaceInteractive = Color(0xFF252732)
    val SurfaceCardPressed = Color(0xFF2B2E3B)
    val SwitchTrackOff = Color(0xFF343745)

    val TextPrimary = Color(0xFFF3F4F8)
    val TextSecondary = Color(0xFF8B90A0)
    val TextChevron = Color(0xFF727686)
    val Destructive = Color(0xFFEF6565)

    const val MotionFastMs = 180
    const val MotionMediumMs = 260
}
