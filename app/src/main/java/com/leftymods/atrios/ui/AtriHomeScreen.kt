package com.leftymods.atrios.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.VolumeUp
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.leftymods.atrios.AtriAccountState
import com.leftymods.atrios.model.SpeakerStatus
import com.leftymods.atrios.model.YMusicOrb
import com.leftymods.atrios.ui.theme.AppPalette
import com.leftymods.atrios.ui.theme.TypeUI
import java.util.Locale

private data class WavePreset(val label: String, val mode: String, val query: String?)

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun AtriHomeScreen(
    status: SpeakerStatus,
    speakerName: String,
    transportLabel: String,
    accountState: AtriAccountState,
    palette: AppPalette,
    volumePct: Int,
    progressFrac: Float = 0f,
    orbs: List<YMusicOrb> = emptyList(),
    onBlobTap: () -> Unit,
    onPrev: () -> Unit,
    onPlayPause: () -> Unit,
    onNext: () -> Unit,
    onSeek: (Long) -> Unit = {},
    onPlayWavePreset: (mode: String, query: String?) -> Unit = { _, _ -> },
    onOpenVolume: () -> Unit,
    onOpenEq: () -> Unit,
    onOpenIntegrations: () -> Unit,
    @Suppress("UNUSED_PARAMETER") onOpenTimers: () -> Unit,
    embeddedInSpeakerView: Boolean = false,
    isSpeakerConnected: Boolean = transportLabel.isNotBlank() && !transportLabel.equals("Не в сети", ignoreCase = true)
) {
    val ym = status.ymusic
    val isPlaying = ym.state == "playing"
    val isLoading = ym.state == "loading"
    val hasTrack = ym.title.isNotBlank()
    val accountDisplay = if (accountState.username.contains("@")) accountState.username else "@${accountState.username}"
    var showWaveSheet by remember { mutableStateOf(false) }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
            .let { if (embeddedInSpeakerView) it else it.statusBarsPadding() }
            .padding(bottom = 12.dp),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        // Huge Edge-to-Edge Hero GPU Blob — Living Atri Core & Audio Visualizer
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1.4f)
                .heightIn(min = 250.dp)
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null
                ) { onBlobTap() }
        ) {
            SingleLiquidBlobShaderAura(
                isPlaying = isPlaying || isLoading,
                palette = palette,
                coverUrl = ym.coverUrl,
                audioBass = ym.audioBass,
                audioMid = ym.audioMid,
                audioHigh = ym.audioHigh,
                audioEnergy = ym.audioEnergy,
                audioBeat = ym.audioBeat,
                modifier = Modifier.fillMaxSize()
            )

            // Standalone speaker title + online dot overlay (top-left)
            if (!embeddedInSpeakerView) {
                Column(
                    modifier = Modifier
                        .align(Alignment.TopStart)
                        .padding(top = 6.dp, start = 16.dp, end = 120.dp)
                ) {
                    Text(
                        text = speakerName.ifBlank { "AtriStation" },
                        color = TypeUI.TextPrimary,
                        fontSize = 22.sp,
                        fontWeight = FontWeight.Bold,
                        letterSpacing = (-0.3).sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        Box(
                            modifier = Modifier
                                .size(8.dp)
                                .clip(CircleShape)
                                .background(if (isSpeakerConnected) Color(0xFF4ADE80) else TypeUI.Destructive)
                        )
                        Text(
                            text = buildString {
                                if (isSpeakerConnected) {
                                    append(transportLabel.ifBlank { "В сети" })
                                    if (!transportLabel.equals("В сети", ignoreCase = true)) {
                                        append(" · В сети")
                                    }
                                } else {
                                    append("Не в сети")
                                }
                                if (accountState.loggedIn) append(" · $accountDisplay")
                            },
                            color = TypeUI.TextSecondary,
                            fontSize = 12.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                }
            }

            // Top-right floating Wave trigger pill
            if (ym.loggedIn) {
                Box(
                    modifier = Modifier
                        .align(Alignment.TopEnd)
                        .padding(top = 6.dp, end = 16.dp)
                ) {
                    WaveTriggerPill(
                        palette = palette,
                        onClick = { showWaveSheet = true }
                    )
                }
            }

            // Center hero core indicator + state label + frosted caption pill
            Column(
                modifier = Modifier.align(Alignment.Center),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                if (isLoading) {
                    CircularProgressIndicator(
                        color = Color.White,
                        strokeWidth = 2.8.dp,
                        modifier = Modifier.size(38.dp)
                    )
                } else {
                    Icon(
                        imageVector = when {
                            isPlaying -> Icons.Rounded.GraphicEq
                            ym.loggedIn -> Icons.Rounded.PlayArrow
                            else -> Icons.Rounded.Mic
                        },
                        contentDescription = null,
                        tint = Color.White,
                        modifier = Modifier.size(42.dp)
                    )
                }

                Text(
                    text = when {
                        isLoading -> "Загрузка…"
                        isPlaying -> "Играет"
                        ym.loggedIn -> "Моя волна"
                        else -> "Атри готова"
                    },
                    color = Color.White,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.Bold
                )

                Surface(
                    shape = RoundedCornerShape(99.dp),
                    color = Color(0x55000000)
                ) {
                    Text(
                        text = if (isPlaying) "Нажмите для паузы" else "Нажмите для запуска",
                        color = Color.White.copy(alpha = 0.85f),
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium,
                        modifier = Modifier.padding(horizontal = 12.dp, vertical = 4.dp)
                    )
                }
            }
        }

        // Bottom Content: Flagship Player Card + 3-Column Quick Action Tiles
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            // Flagship Player Card
            if (hasTrack) {
                var draggingFrac by remember(ym.trackId) { mutableStateOf<Float?>(null) }
                val shownFrac = (draggingFrac ?: progressFrac).coerceIn(0f, 1f)
                val shownPosMs = if (ym.durationMs > 0L) (shownFrac * ym.durationMs).toLong() else 0L

                AtriSurfaceCard(
                    shape = RoundedCornerShape(24.dp),
                    containerColor = palette.cardBg,
                    contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp)
                ) {
                    Column(
                        modifier = Modifier.fillMaxWidth(),
                        verticalArrangement = Arrangement.spacedBy(10.dp)
                    ) {
                        // Row 1: Track Info
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            AsyncCoverArt(
                                url = ym.coverUrl,
                                shape = RoundedCornerShape(14.dp),
                                modifier = Modifier.size(54.dp)
                            )
                            Spacer(Modifier.width(14.dp))
                            Column(
                                modifier = Modifier.weight(1f),
                                verticalArrangement = Arrangement.spacedBy(2.dp)
                            ) {
                                Text(
                                    text = ym.title,
                                    color = TypeUI.TextPrimary,
                                    fontSize = 16.sp,
                                    fontWeight = FontWeight.Bold,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                                Text(
                                    text = ym.artist.ifBlank { if (ym.loggedIn) "Яндекс Музыка" else "AtriStation" },
                                    color = TypeUI.TextSecondary,
                                    fontSize = 13.sp,
                                    fontWeight = FontWeight.Medium,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                            }
                            if (isPlaying) {
                                Spacer(Modifier.width(8.dp))
                                Icon(
                                    imageVector = Icons.Rounded.GraphicEq,
                                    contentDescription = null,
                                    tint = palette.accent,
                                    modifier = Modifier.size(18.dp)
                                )
                            }
                        }

                        // Row 2: Seek Bar + Timestamps
                        if (ym.durationMs > 0L) {
                            Column(
                                modifier = Modifier.fillMaxWidth(),
                                verticalArrangement = Arrangement.spacedBy(2.dp)
                            ) {
                                Slider(
                                    value = shownFrac,
                                    onValueChange = { draggingFrac = it },
                                    onValueChangeFinished = {
                                        val target = draggingFrac
                                        draggingFrac = null
                                        if (target != null && ym.durationMs > 0L) {
                                            onSeek((target.coerceIn(0f, 1f) * ym.durationMs).toLong())
                                        }
                                    },
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .height(22.dp),
                                    colors = SliderDefaults.colors(
                                        thumbColor = palette.accent,
                                        activeTrackColor = palette.accent,
                                        inactiveTrackColor = TypeUI.SwitchTrackOff
                                    )
                                )
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .padding(horizontal = 2.dp),
                                    horizontalArrangement = Arrangement.SpaceBetween
                                ) {
                                    Text(
                                        text = formatDurationMs(shownPosMs),
                                        color = TypeUI.TextSecondary,
                                        fontSize = 11.sp,
                                        style = TextStyle(fontFeatureSettings = "tnum")
                                    )
                                    Text(
                                        text = formatDurationMs(ym.durationMs),
                                        color = TypeUI.TextSecondary,
                                        fontSize = 11.sp,
                                        style = TextStyle(fontFeatureSettings = "tnum")
                                    )
                                }
                            }
                        }

                        // Row 3: Centered Transport Controls
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(20.dp, Alignment.CenterHorizontally),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            IconButton(
                                onClick = onPrev,
                                enabled = ym.canPrev,
                                modifier = Modifier
                                    .size(44.dp)
                                    .clip(CircleShape)
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.SkipPrevious,
                                    contentDescription = "Назад",
                                    tint = if (ym.canPrev) TypeUI.TextPrimary else TypeUI.TextPrimary.copy(alpha = 0.25f),
                                    modifier = Modifier.size(26.dp)
                                )
                            }

                            IconButton(
                                onClick = onPlayPause,
                                modifier = Modifier
                                    .size(52.dp)
                                    .clip(CircleShape)
                                    .background(palette.accent)
                            ) {
                                Icon(
                                    imageVector = if (isPlaying) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                                    contentDescription = "Пуск/Пауза",
                                    tint = palette.onAccent,
                                    modifier = Modifier.size(28.dp)
                                )
                            }

                            IconButton(
                                onClick = onNext,
                                enabled = ym.canNext && !isLoading,
                                modifier = Modifier
                                    .size(44.dp)
                                    .clip(CircleShape)
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.SkipNext,
                                    contentDescription = "Вперёд",
                                    tint = if (ym.canNext && !isLoading) TypeUI.TextPrimary else TypeUI.TextPrimary.copy(alpha = 0.25f),
                                    modifier = Modifier.size(26.dp)
                                )
                            }
                        }
                    }
                }
            }

            // Sleek Compact 3-Column Quick Action Tiles
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                QuickTile(
                    icon = Icons.AutoMirrored.Rounded.VolumeUp,
                    title = "Громкость",
                    subtitle = "$volumePct%",
                    subtitleColor = palette.accent,
                    subtitleWeight = FontWeight.Medium,
                    accent = palette.accent,
                    containerColor = palette.cardBg,
                    modifier = Modifier.weight(1f),
                    onClick = onOpenVolume
                )
                QuickTile(
                    icon = Icons.Rounded.Equalizer,
                    title = "Эквалайзер",
                    subtitle = "5 полос",
                    subtitleColor = TypeUI.TextSecondary,
                    accent = palette.accent,
                    containerColor = palette.cardBg,
                    modifier = Modifier.weight(1f),
                    onClick = onOpenEq
                )
                QuickTile(
                    icon = Icons.Rounded.MusicNote,
                    title = if (ym.loggedIn) "Волна" else "Музыка",
                    subtitle = if (ym.loggedIn) "Настроить" else "Войти",
                    subtitleColor = TypeUI.TextSecondary,
                    accent = if (ym.loggedIn) Color(0xFF4ADE80) else palette.accent,
                    containerColor = palette.cardBg,
                    modifier = Modifier.weight(1f),
                    onClick = {
                        if (ym.loggedIn) showWaveSheet = true else onOpenIntegrations()
                    }
                )
            }
        }
    }

    if (showWaveSheet) {
        val corePresets = remember {
            listOf(
                WavePreset("Моя волна", "wave", null),
                WavePreset("Мне нравится", "likes", null),
                WavePreset("Тренды", "chart", null)
            )
        }
        val moodPresets = remember {
            listOf(
                WavePreset("Бодрое", "station", "mood:energetic"),
                WavePreset("Весёлое", "station", "mood:happy"),
                WavePreset("Спокойное", "station", "mood:calm"),
                WavePreset("Грустное", "station", "mood:sad"),
                WavePreset("Романтичное", "station", "mood:romantic")
            )
        }
        val activityPresets = remember {
            listOf(
                WavePreset("За работой", "station", "activity:work"),
                WavePreset("Тренировка", "station", "activity:workout"),
                WavePreset("В дороге", "station", "activity:driving"),
                WavePreset("Вечеринка", "station", "activity:party"),
                WavePreset("Перед сном", "station", "activity:fall-asleep")
            )
        }
        ModalBottomSheet(
            onDismissRequest = { showWaveSheet = false },
            containerColor = palette.surfaceBg,
            shape = RoundedCornerShape(topStart = TypeUI.RadiusSheet, topEnd = TypeUI.RadiusSheet)
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp)
            ) {
                AtriSectionTitle(
                    text = "Настройка Моей волны",
                    subtitle = "Выберите настроение, занятие или персональную сферу"
                )
                Text("Основное", color = palette.accent, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    corePresets.forEach { preset ->
                        WavePresetPill(
                            label = preset.label,
                            containerColor = palette.cardBg,
                            onClick = {
                                showWaveSheet = false
                                onPlayWavePreset(preset.mode, preset.query)
                            }
                        )
                    }
                }

                Text("Под настроение", color = palette.accent, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    moodPresets.forEach { preset ->
                        WavePresetPill(
                            label = preset.label,
                            containerColor = palette.cardBg,
                            onClick = {
                                showWaveSheet = false
                                onPlayWavePreset(preset.mode, preset.query)
                            }
                        )
                    }
                }

                Text("Под занятие", color = palette.accent, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    activityPresets.forEach { preset ->
                        WavePresetPill(
                            label = preset.label,
                            containerColor = palette.cardBg,
                            onClick = {
                                showWaveSheet = false
                                onPlayWavePreset(preset.mode, preset.query)
                            }
                        )
                    }
                }

                if (orbs.isNotEmpty()) {
                    Text("Персональные сферы", color = palette.accent, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        orbs.take(12).forEach { orb ->
                            WavePresetPill(
                                label = orb.title,
                                containerColor = palette.cardBg,
                                onClick = {
                                    showWaveSheet = false
                                    onPlayWavePreset(orb.mode, orb.query.ifBlank { null })
                                }
                            )
                        }
                    }
                }

                Spacer(Modifier.height(16.dp))
            }
        }
    }
}

@Composable
private fun WaveTriggerPill(
    palette: AppPalette,
    onClick: () -> Unit
) {
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(TypeUI.RadiusPill),
        color = Color(0xAA1C1F2B),
        border = BorderStroke(1.dp, Color.White.copy(alpha = 0.14f))
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 13.dp, vertical = 7.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(5.dp)
        ) {
            Icon(
                Icons.Rounded.Tune,
                contentDescription = "Настроить волну",
                tint = palette.accent,
                modifier = Modifier.size(15.dp)
            )
            Text(
                "Волна",
                color = TypeUI.TextPrimary,
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold
            )
        }
    }
}

@Composable
private fun WavePresetPill(
    label: String,
    containerColor: Color,
    onClick: () -> Unit
) {
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(TypeUI.RadiusPill),
        color = containerColor,
        border = BorderStroke(1.dp, TypeUI.Hairline)
    ) {
        Text(
            text = label,
            color = TypeUI.TextPrimary,
            fontSize = 13.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 8.dp)
        )
    }
}

private fun formatDurationMs(ms: Long): String {
    val totalSec = (ms / 1000L).coerceAtLeast(0L)
    val min = totalSec / 60L
    val sec = totalSec % 60L
    return String.format(Locale.US, "%d:%02d", min, sec)
}

@Composable
private fun QuickTile(
    icon: ImageVector,
    title: String,
    subtitle: String,
    subtitleColor: Color,
    subtitleWeight: FontWeight = FontWeight.Normal,
    accent: Color,
    containerColor: Color,
    modifier: Modifier = Modifier,
    onClick: () -> Unit
) {
    Surface(
        onClick = onClick,
        modifier = modifier,
        shape = RoundedCornerShape(20.dp),
        color = containerColor,
        border = BorderStroke(1.dp, TypeUI.Hairline)
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            AtriIconBadge(
                icon = icon,
                tint = accent,
                size = 34.dp,
                iconSize = 18.dp
            )
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(
                    text = title,
                    color = TypeUI.TextPrimary,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                Text(
                    text = subtitle,
                    color = subtitleColor,
                    fontSize = 12.sp,
                    fontWeight = subtitleWeight,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}
