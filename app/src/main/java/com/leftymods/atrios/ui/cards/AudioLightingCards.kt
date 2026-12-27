package com.leftymods.atrios.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.VolumeOff
import androidx.compose.material.icons.automirrored.rounded.VolumeUp
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.leftymods.atrios.model.AiStatus
import com.leftymods.atrios.model.AlarmItem
import com.leftymods.atrios.model.DeviceCapabilities
import com.leftymods.atrios.model.MusicQuality
import com.leftymods.atrios.model.SpeakerStatus
import com.leftymods.atrios.model.TimerItem
import com.leftymods.atrios.model.VoicePreference
import com.leftymods.atrios.model.WeatherOption
import com.leftymods.atrios.model.WeatherSettings
import com.leftymods.atrios.ui.theme.TypeUI
import kotlinx.coroutines.delay
import java.util.TimeZone


@Composable
fun AudioCard(
    volume: Float,
    mute: Boolean,
    speakersDesc: String,
    onVolumeChange: (Float) -> Unit,
    onVolumeCommit: (Int) -> Unit,
    onToggleMute: () -> Unit,
    onAudioTest: () -> Unit,
    showAudioTest: Boolean = false
) {
    val accent = MaterialTheme.colorScheme.primary
    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = MaterialTheme.colorScheme.surfaceVariant,
        contentPadding = PaddingValues(18.dp)
    ) {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    AtriIconBadge(
                        icon = if (mute || volume.toInt() == 0) Icons.AutoMirrored.Rounded.VolumeOff else Icons.AutoMirrored.Rounded.VolumeUp,
                        tint = if (mute) TypeUI.Destructive else accent,
                        size = 38.dp,
                        iconSize = 20.dp
                    )
                    Column {
                        Text(
                            text = "Громкость",
                            color = TypeUI.TextPrimary,
                            fontSize = 15.sp,
                            fontWeight = FontWeight.SemiBold
                        )

                    }
                }
                Text(
                    text = "${volume.toInt()}%",
                    color = accent,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    softWrap = false
                )
            }
            Slider(
                value = volume,
                onValueChange = onVolumeChange,
                onValueChangeFinished = { onVolumeCommit(volume.toInt()) },
                valueRange = 0f..100f,
                colors = SliderDefaults.colors(
                    thumbColor = accent,
                    activeTrackColor = accent,
                    inactiveTrackColor = TypeUI.SwitchTrackOff
                )
            )
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                AtriPillButton(
                    text = if (mute) "Вкл. звук" else "Без звука",
                    accentColor = if (mute) TypeUI.Destructive else accent,
                    onClick = onToggleMute
                )
                if (showAudioTest) {
                    AtriPillButton(
                        text = "Тест звука",
                        accentColor = accent,
                        onClick = onAudioTest
                    )
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun LedAndScreenCard(
    capabilities: DeviceCapabilities,
    currentScreenMode: String,
    currentRingMode: String,
    onSetScreen: (String, String?, String?) -> Unit,
    onSetRing: (String) -> Unit
) {
    var tickerText by remember { mutableStateOf("") }
    var eyesState by remember { mutableStateOf("happy") }
    val accent = MaterialTheme.colorScheme.primary

    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = MaterialTheme.colorScheme.surfaceVariant,
        contentPadding = PaddingValues(18.dp)
    ) {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.LightMode,
                    tint = accent,
                    size = 38.dp,
                    iconSize = 20.dp
                )
                Text(
                    text = "LED-экран и кольцо",
                    color = TypeUI.TextPrimary,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold
                )
            }

            if (capabilities.hasLedMatrix) {
                Text("Режим матрицы", color = TypeUI.TextSecondary, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    val modes = listOf(
                        "clock" to "Часы",
                        "kisser" to "Kisser",
                        "eyes" to "Глаза",
                        "off" to "Выкл"
                    )
                    modes.forEach { (mode, label) ->
                        FilterChip(
                            selected = currentScreenMode == mode,
                            onClick = {
                                if (mode == "eyes") {
                                    onSetScreen("eyes", eyesState, null)
                                } else {
                                    onSetScreen(mode, null, null)
                                }
                            },
                            label = { Text(label) }
                        )
                    }
                }

                if (currentScreenMode == "eyes") {
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf(
                            "happy" to "Весёлые",
                            "neutral" to "Спокойные",
                            "sleepy" to "Сонные",
                            "love" to "Любовь"
                        ).forEach { (st, lbl) ->
                            AssistChip(
                                onClick = {
                                    eyesState = st
                                    onSetScreen("eyes", st, null)
                                },
                                label = { Text(lbl) }
                            )
                        }
                    }
                }

                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    OutlinedTextField(
                        value = tickerText,
                        onValueChange = { tickerText = it },
                        label = { Text("Бегущая строка") },
                        modifier = Modifier.weight(1f),
                        singleLine = true
                    )
                    Button(
                        onClick = {
                            if (tickerText.isNotBlank()) {
                                onSetScreen("ticker", null, tickerText.trim())
                            }
                        },
                        shape = RoundedCornerShape(TypeUI.RadiusPill)
                    ) { Text("OK") }
                }
            }

            if (capabilities.hasRgbRing) {
                Text("Верхнее RGB-кольцо", color = TypeUI.TextSecondary, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    listOf(
                        "rainbow" to "Радуга",
                        "volume" to "Громкость",
                        "amber" to "Янтарный",
                        "blue" to "Синий",
                        "green" to "Зелёный",
                        "red" to "Красный",
                        "off" to "Выкл"
                    ).forEach { (mode, label) ->
                        FilterChip(
                            selected = currentRingMode == mode,
                            onClick = { onSetRing(mode) },
                            label = { Text(label) }
                        )
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)

@Composable
fun MusicQualityCard(quality: MusicQuality?, onChange: (MusicQuality) -> Unit) {
    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = MaterialTheme.colorScheme.surfaceVariant,
        contentPadding = PaddingValues(18.dp)
    ) {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            if (quality == null) {
                Text("Для этой настройки обновите прошивку колонки.", color = TypeUI.TextSecondary, fontSize = 13.sp)
            } else {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    MusicQuality.entries.forEach { option ->
                        FilterChip(
                            selected = quality == option,
                            onClick = { if (quality != option) onChange(option) },
                            label = { Text(option.label) }
                        )
                    }
                }
            }
        }
    }
}
