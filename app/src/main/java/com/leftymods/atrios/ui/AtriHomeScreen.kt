package com.leftymods.atrios.ui

import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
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
import androidx.compose.material.icons.rounded.Radio
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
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

private data class WaveBadgeStyle(
    val title: String,
    val subtitle: String,
    val color: Color,
    val canClearSeed: Boolean
)

private fun resolveWaveBadgeStyle(
    mode: String,
    station: String,
    waveLabel: String,
    waveSeedTitle: String,
    radioTitle: String,
    fallbackAccent: Color
): WaveBadgeStyle? {
    val st = station.lowercase()
    val ml = mode.lowercase()
    if (ml == "radio") {
        val label = radioTitle.trim()
        return WaveBadgeStyle(
            title = if (label.isNotBlank()) "Радио · $label" else "Радио",
            subtitle = "Нажмите × для Моей волны",
            color = Color(0xFF4DA3FF),
            canClearSeed = true
        )
    }
    val isWave = ml == "wave" || ml == "station" || st.isNotBlank() || waveLabel.isNotBlank() || waveSeedTitle.isNotBlank()
    if (!isWave) return null
    val hasSeed = waveSeedTitle.isNotBlank() || (st.isNotBlank() && st != "user:onyourwave")
    val (label, color) = when {
        waveSeedTitle.isNotBlank() || st.startsWith("track:") ->
            "по треку «${waveSeedTitle.ifBlank { st.removePrefix("track:") }}»" to Color(0xFFC084FC)
        st.contains("calm") || st.contains("chill") || st.contains("sleep") || waveLabel.contains("спокой", true) ->
            waveLabel.ifBlank { "Спокойно" } to Color(0xFF2DD4BF)
        st.contains("energetic") || st.contains("run") || st.contains("workout") || st.contains("party") || waveLabel.contains("ритмич", true) || waveLabel.contains("бодр", true) ->
            waveLabel.ifBlank { "Ритмично и бодро" } to Color(0xFFFB923C)
        st.contains("sad") || waveLabel.contains("груст", true) ->
            waveLabel.ifBlank { "Грустно" } to Color(0xFF818CF8)
        st.contains("happy") || waveLabel.contains("весел", true) ->
            waveLabel.ifBlank { "Весело" } to Color(0xFFFBBF24)
        st.contains("romantic") || st.contains("love") || waveLabel.contains("романт", true) ->
            waveLabel.ifBlank { "Романтично" } to Color(0xFFF472B6)
        st.contains("driving") ->
            waveLabel.ifBlank { "В дорогу" } to Color(0xFF38BDF8)
        st.contains("work") ->
            waveLabel.ifBlank { "Для работы" } to Color(0xFF60A5FA)
        st.startsWith("genre:") ->
            waveLabel.ifBlank { st.removePrefix("genre:").replaceFirstChar { it.uppercase() } } to Color(0xFFA78BFA)
        ml == "likes" ->
            "Мне нравится" to Color(0xFF34D399)
        else ->
            waveLabel.ifBlank { "Под ваш вкус" } to fallbackAccent
    }
    val sub = if (hasSeed) "Нажмите × чтобы сбросить настройку волны" else "Яндекс Музыка · персональный поток"
    return WaveBadgeStyle(
        title = "Моя волна · $label",
        subtitle = sub,
        color = color,
        canClearSeed = hasSeed
    )
}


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
    onPlayRadio: (name: String, url: String) -> Unit = { _, _ -> },
    onStopRadio: () -> Unit = {},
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
    var showRadioSheet by remember { mutableStateOf(false) }
    val reducedMotion = rememberReducedMotion()

    val bgColor = MaterialTheme.colorScheme.background
    val onSurface = MaterialTheme.colorScheme.onSurface
    val onSurfaceVariant = MaterialTheme.colorScheme.onSurfaceVariant
    val surfaceVariant = MaterialTheme.colorScheme.surfaceVariant

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(bgColor)
    ) {
        // Layer 1: Full-Bleed Hero Liquid Blob (fills entire screen behind transparent top bar and frosted bottom dock)
        Box(
            modifier = Modifier
                .fillMaxSize()
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null
                ) { onBlobTap() },
            contentAlignment = Alignment.Center
        ) {
            SingleLiquidBlobShaderAura(
                isPlaying = isPlaying || isLoading,
                palette = palette,
                coverUrl = ym.coverUrl,
                audioColorMode = ym.mode.equals("radio", ignoreCase = true),
                audioBass = ym.audioBass,
                audioMid = ym.audioMid,
                audioHigh = ym.audioHigh,
                audioEnergy = ym.audioEnergy,
                audioBeat = ym.audioBeat,
                modifier = Modifier.fillMaxSize()
            )

            // Standalone speaker header (top-left)
            if (!embeddedInSpeakerView) {
                Column(
                    modifier = Modifier
                        .align(Alignment.TopStart)
                        .statusBarsPadding()
                        .padding(16.dp)
                ) {
                    Text(
                        text = speakerName.ifBlank { "AtriStation" },
                        color = onSurface,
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
                                .background(if (isSpeakerConnected) TypeUI.Success else TypeUI.Destructive)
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
                            color = onSurfaceVariant,
                            fontSize = 12.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                }
            }


            // Mood-colored "Моя волна" banner or "Радио ×" switch pill under Atri Station header
            val isRadioMode = ym.mode.equals("radio", ignoreCase = true)
            val waveBadge = resolveWaveBadgeStyle(
                mode = ym.mode,
                station = ym.station,
                waveLabel = ym.waveLabel,
                waveSeedTitle = ym.waveSeedTitle,
                radioTitle = ym.title,
                fallbackAccent = palette.accent
            )
            if (waveBadge != null) {
                Surface(
                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                    color = palette.cardBg.copy(alpha = 0.72f),
                    border = BorderStroke(1.dp, waveBadge.color.copy(alpha = 0.42f)),
                    modifier = Modifier
                        .align(Alignment.TopStart)
                        .statusBarsPadding()
                        .padding(top = if (embeddedInSpeakerView) 74.dp else 80.dp, start = 16.dp, end = 16.dp)
                        .clip(RoundedCornerShape(TypeUI.RadiusPill))
                        .clickable {
                            if (isRadioMode) {
                                onPlayWavePreset("wave", null)
                            } else if (ym.loggedIn) {
                                showWaveSheet = true
                            } else {
                                onOpenIntegrations()
                            }
                        }
                ) {
                    Row(
                        modifier = Modifier.padding(
                            start = 10.dp,
                            end = if (waveBadge.canClearSeed) 5.dp else 12.dp,
                            top = 6.dp,
                            bottom = 6.dp
                        ),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(7.dp)
                    ) {
                        // Subtle glowing indicator dot
                        Box(
                            modifier = Modifier
                                .size(16.dp)
                                .clip(CircleShape)
                                .background(waveBadge.color.copy(alpha = 0.22f)),
                            contentAlignment = Alignment.Center
                        ) {
                            Box(
                                modifier = Modifier
                                    .size(7.dp)
                                    .clip(CircleShape)
                                    .background(waveBadge.color)
                            )
                        }
                        Text(
                            text = waveBadge.title,
                            color = onSurface,
                            fontSize = 12.5.sp,
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 1,
                            softWrap = false
                        )
                        if (waveBadge.subtitle.isNotBlank()) {
                            Text(
                                text = "·",
                                color = waveBadge.color.copy(alpha = 0.8f),
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Bold
                            )
                            Text(
                                text = waveBadge.subtitle,
                                color = waveBadge.color.copy(alpha = 0.92f),
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Medium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f, fill = false)
                            )
                        }
                        if (waveBadge.canClearSeed) {
                            Box(
                                modifier = Modifier
                                    .size(22.dp)
                                    .clip(CircleShape)
                                    .background(waveBadge.color.copy(alpha = 0.22f))
                                    .clickable { onPlayWavePreset("wave", null) },
                                contentAlignment = Alignment.Center
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.Close,
                                    contentDescription = if (isRadioMode) "Переключиться на Мою волну" else "Сбросить волну по треку",
                                    tint = onSurface,
                                    modifier = Modifier.size(13.dp)
                                )
                            }
                        }
                    }
                }
            }

            // Clean center overlay positioned in the upper-middle visual sweet spot
            Column(
                modifier = Modifier.padding(
                    top = if (waveBadge != null) 118.dp else 56.dp,
                    bottom = if (hasTrack) 190.dp else 110.dp
                ),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(6.dp)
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
                        modifier = Modifier.size(44.dp)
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
                    fontSize = 20.sp,
                    fontWeight = FontWeight.Bold,
                    letterSpacing = (-0.3).sp
                )

                Text(
                    text = if (isPlaying) "Тап — пауза" else "Нажмите для запуска",
                    color = Color.White.copy(alpha = 0.72f),
                    fontSize = 12.sp
                )
            }
        }

        // Layer 2: Unified Frosted Glass Bottom Dock
        Surface(
            modifier = Modifier
                .fillMaxWidth()
                .align(Alignment.BottomCenter)
                .padding(start = 16.dp, end = 16.dp, bottom = 12.dp),
            shape = RoundedCornerShape(26.dp),
            color = surfaceVariant.copy(alpha = 0.78f),
            border = BorderStroke(1.dp, Color.White.copy(alpha = 0.14f)),
            shadowElevation = 12.dp
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 14.dp, vertical = 12.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                // Compact Flagship Player
                if (hasTrack) {
                    var draggingFrac by remember(ym.trackId) { mutableStateOf<Float?>(null) }
                    val shownFrac = (draggingFrac ?: progressFrac).coerceIn(0f, 1f)
                    val shownPosMs = if (ym.durationMs > 0L) (shownFrac * ym.durationMs).toLong() else 0L

                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp)
                    ) {
                        AsyncCoverArt(
                            url = ym.coverUrl,
                            shape = RoundedCornerShape(12.dp),
                            modifier = Modifier.size(48.dp)
                        )

                        Column(
                            modifier = Modifier.weight(1f),
                            verticalArrangement = Arrangement.spacedBy(2.dp)
                        ) {
                            Text(
                                text = ym.title,
                                color = onSurface,
                                fontSize = 15.sp,
                                fontWeight = FontWeight.Bold,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            Text(
                                text = ym.artist.ifBlank { if (ym.loggedIn) "Яндекс Музыка" else "AtriStation" },
                                color = onSurfaceVariant,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Medium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                        }

                        Row(
                            horizontalArrangement = Arrangement.spacedBy(2.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            IconButton(
                                onClick = onPrev,
                                enabled = ym.canPrev,
                                modifier = Modifier
                                    .size(48.dp)
                                    .clip(CircleShape)
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.SkipPrevious,
                                    contentDescription = "Назад",
                                    tint = if (ym.canPrev) onSurface else onSurface.copy(alpha = 0.25f),
                                    modifier = Modifier.size(22.dp)
                                )
                            }

                            IconButton(
                                onClick = onPlayPause,
                                modifier = Modifier
                                    .size(48.dp)
                                    .clip(CircleShape)
                                    .background(palette.accent)
                            ) {
                            Crossfade(
                                targetState = isPlaying,
                                animationSpec = if (reducedMotion) snap() else tween(160),
                                label = "playPauseIcon",
                                modifier = Modifier.size(24.dp)
                            ) { playing ->
                                Icon(
                                    imageVector = if (playing) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                                    contentDescription = "Пуск/Пауза",
                                    tint = palette.onAccent
                                )
                            }
                            }

                            IconButton(
                                onClick = onNext,
                                enabled = ym.canNext && !isLoading,
                                modifier = Modifier
                                    .size(48.dp)
                                    .clip(CircleShape)
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.SkipNext,
                                    contentDescription = "Вперёд",
                                    tint = if (ym.canNext && !isLoading) onSurface else onSurface.copy(alpha = 0.25f),
                                    modifier = Modifier.size(22.dp)
                                )
                            }
                        }
                    }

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
                                    .height(20.dp),
                                colors = SliderDefaults.colors(
                                    thumbColor = palette.accent,
                                    activeTrackColor = palette.accent,
                                    inactiveTrackColor = onSurface.copy(alpha = 0.16f)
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
                                    color = onSurfaceVariant,
                                    fontSize = 11.sp,
                                    style = TextStyle(fontFeatureSettings = "tnum")
                                )
                                Text(
                                    text = formatDurationMs(ym.durationMs),
                                    color = onSurfaceVariant,
                                    fontSize = 11.sp,
                                    style = TextStyle(fontFeatureSettings = "tnum")
                                )
                            }
                        }
                    }

                    HorizontalDivider(color = TypeUI.Hairline)
                }

                // Inline 3-Pill Control Strip
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    DockControlPill(
                        icon = Icons.AutoMirrored.Rounded.VolumeUp,
                        label = "$volumePct%",
                        iconTint = palette.accent,
                        modifier = Modifier.weight(1f),
                        onClick = onOpenVolume
                    )
                    DockControlPill(
                        icon = Icons.Rounded.Equalizer,
                        label = "EQ",
                        iconTint = palette.accent,
                        modifier = Modifier.weight(1f),
                        onClick = onOpenEq
                    )
                    DockControlPill(
                        icon = if (ym.loggedIn) Icons.Rounded.Tune else Icons.Rounded.MusicNote,
                        label = if (ym.loggedIn) "Волна" else "Музыка",
                        iconTint = if (ym.loggedIn) TypeUI.Success else palette.accent,
                        modifier = Modifier.weight(1f),
                        onClick = {
                            if (ym.loggedIn) showWaveSheet = true else onOpenIntegrations()
                        }
                    )
                    DockControlPill(
                        icon = Icons.Rounded.Radio,
                        label = "Радио",
                        iconTint = if (ym.mode == "radio" && isPlaying) TypeUI.Success else Color(0xFF4DA3FF),
                        modifier = Modifier.weight(1f),
                        onClick = { showRadioSheet = true }
                    )
                }
            }
        }
    }

    if (showRadioSheet) {
        val radioSheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
        ModalBottomSheet(
            onDismissRequest = { showRadioSheet = false },
            sheetState = radioSheetState,
            containerColor = palette.surfaceBg,
            shape = RoundedCornerShape(topStart = TypeUI.RadiusSheet, topEnd = TypeUI.RadiusSheet)
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 8.dp)
                    .navigationBarsPadding()
            ) {
                RadioSettingsSection(
                    ymStatus = ym,
                    palette = palette,
                    inSheet = true,
                    onPlayRadio = { name, url ->
                        onPlayRadio(name, url)
                        showRadioSheet = false
                    },
                    onStopRadio = {
                        onStopRadio()
                    }
                )
                Spacer(Modifier.height(16.dp))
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
            contentColor = onSurface,
            shape = RoundedCornerShape(topStart = TypeUI.RadiusSheet, topEnd = TypeUI.RadiusSheet)
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp)
            ) {
                Column(modifier = Modifier.fillMaxWidth()) {
                    Text(
                        text = "Настройка Моей волны",
                        color = onSurface,
                        fontSize = 18.sp,
                        fontWeight = FontWeight.SemiBold,
                        letterSpacing = (-0.2).sp
                    )
                    Spacer(modifier = Modifier.height(4.dp))
                    Text(
                        text = "Выберите настроение, занятие или персональную сферу",
                        color = onSurfaceVariant,
                        fontSize = 13.sp,
                        lineHeight = 18.sp
                    )
                }
                Text("Основное", color = palette.accent, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    corePresets.forEach { preset ->
                        WavePresetPill(
                            label = preset.label,
                            containerColor = surfaceVariant,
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
                            containerColor = surfaceVariant,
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
                            containerColor = surfaceVariant,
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
                                containerColor = surfaceVariant,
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
private fun DockControlPill(
    icon: ImageVector,
    label: String,
    iconTint: Color,
    modifier: Modifier = Modifier,
    onClick: () -> Unit
) {
    val onSurface = MaterialTheme.colorScheme.onSurface
    Surface(
        onClick = onClick,
        modifier = modifier.height(44.dp),
        shape = RoundedCornerShape(15.dp),
        color = onSurface.copy(alpha = 0.07f),
        border = BorderStroke(1.dp, onSurface.copy(alpha = 0.08f))
    ) {
        Row(
            modifier = Modifier.fillMaxSize(),
            horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Icon(
                imageVector = icon,
                contentDescription = label,
                tint = iconTint,
                modifier = Modifier.size(18.dp)
            )
            Text(
                text = label,
                color = onSurface,
                fontSize = 13.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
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
    val onSurface = MaterialTheme.colorScheme.onSurface
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(TypeUI.RadiusPill),
        color = containerColor,
        border = BorderStroke(1.dp, onSurface.copy(alpha = 0.12f))
    ) {
        Text(
            text = label,
            color = onSurface,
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
