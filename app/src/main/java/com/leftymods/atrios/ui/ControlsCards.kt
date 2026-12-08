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
fun TelemetryCard(status: SpeakerStatus) {
    val accent = MaterialTheme.colorScheme.primary
    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = MaterialTheme.colorScheme.surfaceVariant,
        contentPadding = PaddingValues(18.dp)
    ) {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.Memory,
                    tint = accent,
                    size = 38.dp,
                    iconSize = 20.dp
                )
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = buildString {
                            val cleanOs = status.os.replace(Regex("\\s*\\(v[^)]+\\)"), "").trim()
                            append(cleanOs.ifBlank { status.os })
                            if (status.fwVersion.isNotBlank()) append(" v${status.fwVersion}")
                        },
                        color = TypeUI.TextPrimary,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    if (status.kernel.isNotBlank()) {
                        Text(
                            text = "Ядро: ${status.kernel}${if (status.arch.isNotBlank()) " (${status.arch})" else ""}",
                            color = TypeUI.TextSecondary,
                            fontSize = 13.sp
                        )
                    }
                }
                if (status.codename.isNotBlank()) {
                    Surface(
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        color = accent.copy(alpha = 0.16f)
                    ) {
                        Text(
                            text = status.codename,
                            color = accent,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp)
                        )
                    }
                }
            }
            HorizontalDivider(color = TypeUI.Hairline)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text("CPU: ${status.cpuTemp} °C", color = TypeUI.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium)
                Text("ОЗУ: ${status.memUsedMb}/${status.memTotalMb} МБ", color = TypeUI.TextPrimary, fontSize = 14.sp)
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                val wifiText = if (status.wifiConnected) {
                    "Wi-Fi: ${status.wifiSsid.ifBlank { "OK" }} (${status.wifiIp})"
                } else {
                    "Wi-Fi: не подключён"
                }
                Text(wifiText, color = TypeUI.TextSecondary, fontSize = 13.sp)
                if (status.capabilities.hasLuxSensor && status.lux != null) {
                    Text("Свет: ${status.lux} лк", color = TypeUI.TextSecondary, fontSize = 13.sp)
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(
                    "Аптайм: ${formatDuration(status.uptimeSec)}",
                    color = TypeUI.TextSecondary,
                    fontSize = 13.sp
                )
                if (status.micMuted) {
                    Text(
                        "Микрофон выкл.",
                        color = TypeUI.Destructive,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                }
            }
        }
    }
}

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
                            text = "Аудио и громкость",
                            color = TypeUI.TextPrimary,
                            fontSize = 15.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                        if (speakersDesc.isNotBlank()) {
                            Text(
                                text = speakersDesc,
                                color = TypeUI.TextSecondary,
                                fontSize = 13.sp
                            )
                        }
                    }
                }
                Text(
                    text = "${volume.toInt()}%",
                    color = accent,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold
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
fun TimersAndAlarmsCard(
    timers: List<TimerItem>,
    alarms: List<AlarmItem>,
    onRefresh: () -> Unit,
    onAddTimer: (Int) -> Unit,
    onCancelTimer: (Int?) -> Unit,
    onAddAlarm: (Int, Int) -> Unit,
    onToggleAlarm: (Int, Int, Boolean) -> Unit = { _, _, _ -> },
    onCancelAlarm: (Int?) -> Unit,
    alarmSound: String = "sunrise_chimes",
    timerSound: String = "crystal_pulse",
    alertSounds: List<Pair<String, String>> = listOf(
        "sunrise_chimes" to "Sunrise Chimes",
        "atri_aurora" to "Atri Aurora",
        "gentle_marimba" to "Gentle Marimba",
        "crystal_pulse" to "Crystal Pulse",
        "morning_bells" to "Morning Bells",
    ),
    onSelectAlarmSound: (String) -> Unit = {},
    onSelectTimerSound: (String) -> Unit = {},
    onPreviewSound: (String) -> Unit = {},
    showHeader: Boolean = true
) {
    var confirmCancelTimerId by remember { mutableStateOf<Int?>(null) }
    var confirmCancelTimerAll by remember { mutableStateOf(false) }
    var confirmCancelAlarmId by remember { mutableStateOf<Int?>(null) }
    var confirmCancelAlarmAll by remember { mutableStateOf(false) }
    var selectedSection by rememberSaveable { mutableIntStateOf(0) } // 0 = Будильники, 1 = Таймеры
    val reducedMotion = rememberReducedMotion()
    var showAddAlarm by remember { mutableStateOf(false) }
    var pickHour by remember { mutableIntStateOf(7) }
    var pickMinute by remember { mutableIntStateOf(30) }
    var customMinutes by remember { mutableStateOf("5") }
    var tickElapsed by remember(timers) { mutableIntStateOf(0) }
    LaunchedEffect(timers) {
        if (timers.isNotEmpty()) {
            while (true) {
                delay(1000)
                tickElapsed += 1
            }
        }
    }

    val accent = MaterialTheme.colorScheme.primary
    val surfaceHigh = MaterialTheme.colorScheme.surfaceContainerHigh

    Column(
        modifier = Modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        // Segmented switcher: Alarms | Timers
        Surface(
            shape = RoundedCornerShape(TypeUI.RadiusPill),
            color = MaterialTheme.colorScheme.surfaceVariant,
            border = BorderStroke(1.dp, TypeUI.Hairline),
            modifier = Modifier.fillMaxWidth()
        ) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(4.dp),
                horizontalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                listOf(
                    0 to ("Будильники" + if (alarms.isNotEmpty()) " · ${alarms.size}" else ""),
                    1 to ("Таймеры" + if (timers.isNotEmpty()) " · ${timers.size}" else "")
                ).forEach { (idx, label) ->
                    val active = selectedSection == idx
                    Surface(
                        onClick = { selectedSection = idx },
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        color = if (active) accent else Color.Transparent,
                        modifier = Modifier.weight(1f).height(48.dp)
                    ) {
                        Box(contentAlignment = Alignment.Center) {
                            Text(
                                text = label,
                                color = if (active) Color.White else TypeUI.TextSecondary,
                                fontSize = 14.sp,
                                fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium
                            )
                        }
                    }
                }
            }
        }

        AnimatedVisibility(
    visible = selectedSection == 0,
    enter = atriExpandIn(reducedMotion),
    exit = atriExpandOut(reducedMotion)
) {
            // ===== ALARMS VIEW =====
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
                        Text(
                            text = "Будильники",
                            color = TypeUI.TextPrimary,
                            fontSize = 17.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                            IconButton(onClick = onRefresh) {
                                Icon(Icons.Rounded.Refresh, contentDescription = "Обновить", tint = TypeUI.TextSecondary)
                            }
                            Button(
                                onClick = { showAddAlarm = !showAddAlarm },
                                shape = RoundedCornerShape(TypeUI.RadiusPill),
                                contentPadding = PaddingValues(horizontal = 14.dp, vertical = 8.dp)
                            ) {
                                Icon(Icons.Rounded.Add, contentDescription = null, modifier = Modifier.size(18.dp))
                                Spacer(Modifier.width(4.dp))
                                Text(if (showAddAlarm) "Скрыть" else "Добавить", fontSize = 13.sp)
                            }
                        }
                    }

                    if (showAddAlarm) {
                        Surface(
                            shape = RoundedCornerShape(20.dp),
                            color = surfaceHigh,
                            border = BorderStroke(1.dp, TypeUI.Hairline),
                            modifier = Modifier.fillMaxWidth()
                        ) {
                            Column(
                                modifier = Modifier.fillMaxWidth().padding(16.dp),
                                verticalArrangement = Arrangement.spacedBy(12.dp),
                                horizontalAlignment = Alignment.CenterHorizontally
                            ) {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(16.dp)
                                ) {
                                    // Hour stepper
                                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                                        IconButton(onClick = { pickHour = (pickHour + 1) % 24 }) {
                                            Icon(Icons.Rounded.KeyboardArrowUp, contentDescription = "+1 час", tint = accent)
                                        }
                                        Text(
                                            text = "%02d".format(pickHour),
                                            color = TypeUI.TextPrimary,
                                            fontSize = 36.sp,
                                            fontWeight = FontWeight.Bold
                                        )
                                        IconButton(onClick = { pickHour = (pickHour + 23) % 24 }) {
                                            Icon(Icons.Rounded.KeyboardArrowDown, contentDescription = "-1 час", tint = accent)
                                        }
                                    }
                                    Text(":", color = TypeUI.TextSecondary, fontSize = 32.sp, fontWeight = FontWeight.Bold)
                                    // Minute stepper (step 5 min for fast picking)
                                    Column(horizontalAlignment = Alignment.CenterHorizontally) {
                                        IconButton(onClick = { pickMinute = (pickMinute + 5) % 60 }) {
                                            Icon(Icons.Rounded.KeyboardArrowUp, contentDescription = "+5 мин", tint = accent)
                                        }
                                        Text(
                                            text = "%02d".format(pickMinute),
                                            color = TypeUI.TextPrimary,
                                            fontSize = 36.sp,
                                            fontWeight = FontWeight.Bold
                                        )
                                        IconButton(onClick = { pickMinute = (pickMinute + 55) % 60 }) {
                                            Icon(Icons.Rounded.KeyboardArrowDown, contentDescription = "-5 мин", tint = accent)
                                        }
                                    }
                                }
                                // Quick morning presets
                                FlowRow(
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                    verticalArrangement = Arrangement.spacedBy(6.dp)
                                ) {
                                    listOf(7 to 0, 7 to 30, 8 to 0, 9 to 0).forEach { (h, m) ->
                                        AssistChip(
                                            onClick = { pickHour = h; pickMinute = m },
                                            label = { Text("%02d:%02d".format(h, m)) }
                                        )
                                    }
                                }
                                Button(
                                    onClick = {
                                        onAddAlarm(pickHour, pickMinute)
                                        showAddAlarm = false
                                    },
                                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                                    modifier = Modifier.fillMaxWidth()
                                ) {
                                    Text("Сохранить будильник на %02d:%02d".format(pickHour, pickMinute))
                                }
                            }
                        }
                    }

                    if (alarms.isEmpty()) {
                        Text(
                            text = "Будильников пока нет — нажми «Добавить» или скажи Атри: «Поставь будильник на 7:30».",
                            color = TypeUI.TextSecondary,
                            fontSize = 13.sp,
                            lineHeight = 18.sp
                        )
                    } else {
                        val currentMelodyName = alertSounds.firstOrNull { it.first == alarmSound }?.second ?: alarmSound
                        alarms.forEach { a ->
                            Surface(
                                shape = RoundedCornerShape(20.dp),
                                color = surfaceHigh,
                                border = BorderStroke(1.dp, if (a.enabled) accent.copy(alpha = 0.35f) else TypeUI.Hairline),
                                modifier = Modifier.fillMaxWidth()
                            ) {
                                Row(
                                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically
                                ) {
                                    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                        Text(
                                            text = a.formattedTime,
                                            color = if (a.enabled) TypeUI.TextPrimary else TypeUI.TextSecondary,
                                            fontSize = 32.sp,
                                            fontWeight = FontWeight.Bold
                                        )
                                        Text(
                                            text = if (a.enabled) "Мелодия: $currentMelodyName" else "Выключен",
                                            color = TypeUI.TextSecondary,
                                            fontSize = 12.sp
                                        )
                                    }
                                    Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                                    ) {
                                        AtriSwitch(
                                            checked = a.enabled,
                                            onCheckedChange = { enabled -> onToggleAlarm(a.hour, a.minute, enabled) },
                                            accentColor = accent
                                        )
                                        IconButton(
                                            onClick = { confirmCancelAlarmId = a.id },
                                            modifier = Modifier.size(48.dp)
                                        ) {
                                            Icon(
                                                Icons.Rounded.DeleteOutline,
                                                contentDescription = "Удалить",
                                                tint = TypeUI.Destructive
                                            )
                                        }
                                    }
                                }
                            }
                        }
                        if (alarms.size > 1) {
                            TextButton(onClick = { confirmCancelAlarmAll = true }) {
                                Text("Удалить все будильники", color = TypeUI.Destructive)
                            }
                        }
                    }
                }
            }

            // Alarm melody picker card
            AlertMelodyPickerCard(
                title = "Мелодия будильника",
                selectedId = alarmSound,
                sounds = alertSounds,
                accent = accent,
                onSelect = onSelectAlarmSound,
                onPreview = onPreviewSound
            )
        }
AnimatedVisibility(
    visible = selectedSection == 1,
    enter = atriExpandIn(reducedMotion),
    exit = atriExpandOut(reducedMotion)
) {
            // ===== TIMERS VIEW =====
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
                        Text("Таймеры", color = TypeUI.TextPrimary, fontSize = 17.sp, fontWeight = FontWeight.SemiBold)
                        IconButton(onClick = onRefresh) {
                            Icon(Icons.Rounded.Refresh, contentDescription = "Обновить", tint = TypeUI.TextSecondary)
                        }
                    }

                    if (timers.isEmpty()) {
                        Text("Нет активных таймеров", color = TypeUI.TextSecondary, fontSize = 13.sp)
                    } else {
                        timers.forEach { t ->
                            Surface(
                                shape = RoundedCornerShape(20.dp),
                                color = surfaceHigh,
                                border = BorderStroke(1.dp, accent.copy(alpha = 0.35f)),
                                modifier = Modifier.fillMaxWidth()
                            ) {
                                Row(
                                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 14.dp),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically
                                ) {
                                    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                        val liveRem = (t.remainingSecs - tickElapsed).coerceAtLeast(0)
                                        Text(
                                            text = formatDuration(liveRem),
                                            color = TypeUI.TextPrimary,
                                            fontSize = 28.sp,
                                            fontWeight = FontWeight.Bold
                                        )
                                        Text(
                                            text = "Таймер #${t.id} · из ${formatDuration(t.totalSecs)}",
                                            color = TypeUI.TextSecondary,
                                            fontSize = 12.sp
                                        )
                                    }
                                    TextButton(onClick = { confirmCancelTimerId = t.id }) {
                                        Text("Отменить", color = TypeUI.Destructive)
                                    }
                                }
                            }
                        }
                    }

                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        listOf(60 to "1 мин", 300 to "5 мин", 600 to "10 мин", 900 to "15 мин", 1800 to "30 мин")
                            .forEach { (secs, label) ->
                                AssistChip(onClick = { onAddTimer(secs) }, label = { Text(label) })
                            }
                    }

                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        OutlinedTextField(
                            value = customMinutes,
                            onValueChange = { customMinutes = it.filter(Char::isDigit).take(4) },
                            label = { Text("Минуты") },
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                            modifier = Modifier.weight(1f),
                            singleLine = true
                        )
                        Button(
                            onClick = {
                                val mins = customMinutes.toIntOrNull() ?: 0
                                if (mins in 1..1440) onAddTimer(mins * 60)
                            },
                            shape = RoundedCornerShape(TypeUI.RadiusPill)
                        ) { Text("Запустить") }
                        if (timers.isNotEmpty()) {
                            TextButton(onClick = { confirmCancelTimerAll = true }) {
                                Text("Сброс", color = TypeUI.Destructive)
                            }
                        }
                    }
                }
            }

            // Timer melody picker card
            AlertMelodyPickerCard(
                title = "Мелодия таймера",
                selectedId = timerSound,
                sounds = alertSounds,
                accent = accent,
                onSelect = onSelectTimerSound,
                onPreview = onPreviewSound
            )
        }
    }

    // ---- Destructive confirmations (applied to per-item and clear-all paths) ----
    if (confirmCancelTimerId != null || confirmCancelTimerAll) {
        ConfirmDestructiveDialog(
            title = if (confirmCancelTimerAll) "Отменить все таймеры?" else "Отменить таймер?",
            message = if (confirmCancelTimerAll) {
                "Все активные таймеры будут отменены."
            } else {
                "Таймер будет отменён."
            },
            confirmText = if (confirmCancelTimerAll) "Отменить все" else "Отменить",
            onConfirm = {
                if (confirmCancelTimerAll) onCancelTimer(null) else onCancelTimer(confirmCancelTimerId)
                confirmCancelTimerId = null
                confirmCancelTimerAll = false
            },
            onDismiss = {
                confirmCancelTimerId = null
                confirmCancelTimerAll = false
            }
        )
    }

    if (confirmCancelAlarmId != null || confirmCancelAlarmAll) {
        ConfirmDestructiveDialog(
            title = if (confirmCancelAlarmAll) "Удалить все будильники?" else "Удалить будильник?",
            message = if (confirmCancelAlarmAll) {
                "Все будильники будут удалены."
            } else {
                "Будильник будет удалён."
            },
            confirmText = if (confirmCancelAlarmAll) "Удалить все" else "Удалить",
            onConfirm = {
                if (confirmCancelAlarmAll) onCancelAlarm(null) else onCancelAlarm(confirmCancelAlarmId)
                confirmCancelAlarmId = null
                confirmCancelAlarmAll = false
            },
            onDismiss = {
                confirmCancelAlarmId = null
                confirmCancelAlarmAll = false
            }
        )
    }
}

@Composable
private fun AlertMelodyPickerCard(
    title: String,
    selectedId: String,
    sounds: List<Pair<String, String>>,
    accent: Color,
    onSelect: (String) -> Unit,
    onPreview: (String) -> Unit
) {
    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = MaterialTheme.colorScheme.surfaceVariant,
        contentPadding = PaddingValues(18.dp)
    ) {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            Text(
                text = title,
                color = TypeUI.TextPrimary,
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold
            )
            sounds.forEach { (id, name) ->
                val selected = id == selectedId
                Surface(
                    onClick = { onSelect(id) },
                    shape = RoundedCornerShape(16.dp),
                    color = if (selected) accent.copy(alpha = 0.14f) else MaterialTheme.colorScheme.surfaceContainerHigh,
                    border = BorderStroke(1.dp, if (selected) accent else TypeUI.Hairline),
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                            modifier = Modifier.weight(1f)
                        ) {
                            Icon(
                                imageVector = if (selected) Icons.Rounded.CheckCircle else Icons.Rounded.MusicNote,
                                contentDescription = null,
                                tint = if (selected) accent else TypeUI.TextSecondary,
                                modifier = Modifier.size(20.dp)
                            )
                            Text(
                                text = name,
                                color = TypeUI.TextPrimary,
                                fontSize = 14.sp,
                                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal
                            )
                        }
                        IconButton(
                            onClick = { onPreview(id) },
                            modifier = Modifier.size(36.dp)
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.PlayArrow,
                                contentDescription = "Прослушать",
                                tint = accent
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun RoomCard(room: String, onSave: (String) -> Unit) {
    var name by remember(room) { mutableStateOf(room) }
    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = MaterialTheme.colorScheme.surfaceVariant,
        contentPadding = PaddingValues(18.dp)
    ) {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            OutlinedTextField(
                value = name,
                onValueChange = { name = it.take(50) },
                label = { Text("Комната") },
                modifier = Modifier.fillMaxWidth(),
                singleLine = true
            )
            TextButton(onClick = { onSave(name.trim()) }, enabled = name.trim() != room) {
                Text("Сохранить комнату")
            }
        }
    }
}

@Composable
fun WeatherCard(
    settings: WeatherSettings?,
    forecast: String,
    onSave: (WeatherSettings) -> Unit,
    onForecast: () -> Unit
) {
    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = MaterialTheme.colorScheme.surfaceVariant,
        contentPadding = PaddingValues(18.dp)
    ) {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            if (settings == null) {
                Text("Обновите прошивку колонки, чтобы настроить погоду.", color = TypeUI.TextSecondary, fontSize = 13.sp)
                return@Column
            }
            var city by remember(settings.city) { mutableStateOf(settings.city) }
            var options by remember(settings.options) { mutableStateOf(settings.options) }
            val draft = WeatherSettings(city.trim(), options)

            OutlinedTextField(
                value = city,
                onValueChange = { city = it.take(80) },
                label = { Text("Город") },
                supportingText = { Text("Например, Москва, Россия") },
                modifier = Modifier.fillMaxWidth(),
                singleLine = true
            )
            Text("Дополнительно озвучивать", color = TypeUI.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.SemiBold)
            WeatherOption.entries.forEach { option ->
                VoicePreferenceRow(option.label, option.subtitle, option in options) { checked ->
                    options = if (checked) options + option else options - option
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(
                    onClick = { onSave(draft) },
                    enabled = draft != settings,
                    shape = RoundedCornerShape(TypeUI.RadiusPill)
                ) {
                    Text("Сохранить")
                }
                OutlinedButton(
                    onClick = onForecast,
                    enabled = settings.city.isNotBlank() && draft == settings,
                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                    border = BorderStroke(1.dp, TypeUI.Hairline)
                ) {
                    Text("Показать погоду сейчас")
                }
            }
            if (draft == settings && forecast.isNotBlank()) {
                Text(forecast, color = TypeUI.TextPrimary, fontSize = 14.sp)
            }
            Text(
                "Данные Open-Meteo.",
                color = TypeUI.TextSecondary,
                fontSize = 12.sp
            )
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

@Composable
fun VoicePreferencesCard(
    preferences: Map<VoicePreference, Boolean>?,
    quickCommands: Boolean,
    onChange: (Map<VoicePreference, Boolean>) -> Unit
) {
    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = MaterialTheme.colorScheme.surfaceVariant,
        contentPadding = PaddingValues(18.dp)
    ) {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            if (preferences == null) {
                Text(
                    "Обновите прошивку колонки, чтобы менять эти настройки.",
                    color = TypeUI.TextSecondary,
                    fontSize = 13.sp
                )
                return@Column
            }

            if (!quickCommands) {
                val dialogOptions = listOf(
                    Triple(VoicePreference.ACTIVATION_CHIME, "Звук активации", "Сигнал после слова активации"),
                    Triple(VoicePreference.CONTINUOUS_DIALOG, "Продолжать диалог", "Слушать следующую фразу после ответа"),
                    Triple(VoicePreference.QUIET_REPLY, "Тихий ответ", "Приглушает голос Атри, когда вы говорите тихо"),
                    Triple(VoicePreference.ADAPTIVE_REPLY_VOLUME, "Адаптивная громкость", "Учитывает шум в комнате при озвучивании ответа")
                )
                dialogOptions.forEach { (key, title, description) ->
                    preferences[key]?.let { checked ->
                        VoicePreferenceRow(title, description, checked) { onChange(mapOf(key to it)) }
                    }
                }
                return@Column
            }

            VoicePreferenceRow("Воспроизведение и пауза", "Стоп, хватит, пауза, продолжи, играй",
                preferences[VoicePreference.QUICK_MEDIA] == true) {
                onChange(mapOf(VoicePreference.QUICK_MEDIA to it))
            }
            VoicePreferenceRow("Переключение треков", "Дальше, вперёд, назад, следующий, предыдущий",
                preferences[VoicePreference.QUICK_TRACKS] == true) {
                onChange(mapOf(VoicePreference.QUICK_TRACKS to it))
            }
            VoicePreferenceRow("Оценки треков", "Лайк, лайкни, нравится, дизлайк",
                preferences[VoicePreference.QUICK_FAVORITES] == true) {
                onChange(mapOf(VoicePreference.QUICK_FAVORITES to it))
            }
            VoicePreferenceRow("Громкость", "Тише, потише, громче, погромче", preferences[VoicePreference.QUICK_VOLUME] == true) {
                onChange(mapOf(VoicePreference.QUICK_VOLUME to it))
            }
            VoicePreferenceRow("Bluetooth", "Включи или выключи Bluetooth",
                preferences[VoicePreference.QUICK_BLUETOOTH] == true) {
                onChange(mapOf(VoicePreference.QUICK_BLUETOOTH to it))
            }
            val availableCommands = listOf(
                VoicePreference.QUICK_MEDIA, VoicePreference.QUICK_TRACKS,
                VoicePreference.QUICK_FAVORITES, VoicePreference.QUICK_VOLUME,
                VoicePreference.QUICK_BLUETOOTH
            ).filter(preferences::containsKey)
            val allOn = availableCommands.all { preferences[it] == true }
            TextButton(enabled = availableCommands.isNotEmpty(), onClick = { onChange(availableCommands.associateWith { !allOn }) }) {
                Text(if (allOn) "Выключить все быстрые команды" else "Включить все быстрые команды")
            }
            Text(
                "Команда «Стоп» работает всегда.",
                color = TypeUI.TextSecondary,
                fontSize = 12.sp
            )
        }
    }
}

@Composable
private fun VoicePreferenceRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    onChange: (Boolean) -> Unit
) {
    Row(
        modifier = Modifier.fillMaxWidth().toggleable(
            value = checked,
            role = Role.Switch,
            onValueChange = onChange
        ),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, color = TypeUI.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium)
            if (subtitle.isNotBlank()) {
                Text(
                    subtitle,
                    color = TypeUI.TextSecondary,
                    fontSize = 13.sp,
                    lineHeight = 17.sp
                )
            }
        }
        AtriSwitch(checked = checked, onCheckedChange = null)
    }
}

@Composable
fun MiniBrainAndVadCard(
    sileroVad: com.leftymods.atrios.model.SileroVadStatus?,
    aiMemory: com.leftymods.atrios.model.AiMemoryStatus?,
    onToggleSileroVad: (Boolean) -> Unit,
    onClearMemory: () -> Unit
) {
    var confirmClear by remember { mutableStateOf(false) }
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
                    icon = Icons.Rounded.Psychology,
                    tint = accent,
                    size = 38.dp,
                    iconSize = 20.dp
                )
                Text(
                    text = "Мини-Мозг и Silero VAD v5",
                    color = TypeUI.TextPrimary,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold
                )
            }

            if (sileroVad != null) {
                val vadSubtitle = when {
                    !sileroVad.modelPresent -> "Модель silero_vad.onnx не найдена (RMS фоллбэк)"
                    sileroVad.active -> {
                        val ms = if (sileroVad.avgHopUs > 0L) String.format(java.util.Locale.US, " · %.1f мс/хоп", sileroVad.avgHopUs / 1000.0) else ""
                        "Активен (нейро-детектор речи$ms)"
                    }
                    else -> "Выключен (используется RMS VAD)"
                }
                VoicePreferenceRow(
                    title = "Silero VAD v5",
                    subtitle = vadSubtitle,
                    checked = sileroVad.enabled,
                    onChange = onToggleSileroVad
                )
            }

            if (aiMemory != null) {
                HorizontalDivider(color = TypeUI.Hairline)
                val copies = when {
                    aiMemory.primaryOk && aiMemory.backupOk -> "2 зашифрованные копии OK"
                    aiMemory.primaryOk || aiMemory.backupOk -> "1 копия (автовосстановление)"
                    else -> "База создастся при первой записи"
                }
                val syncTag = if (aiMemory.serverSync) " · leftymods.tech" else ""
                Text(
                    text = "Векторная память ИИ: ${aiMemory.count} / ${aiMemory.maxEntries}",
                    color = TypeUI.TextPrimary,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.Medium
                )
                Text(
                    text = "$copies$syncTag (читает только ИИ)",
                    color = TypeUI.TextSecondary,
                    fontSize = 13.sp
                )
                OutlinedButton(
                    onClick = { confirmClear = true },
                    enabled = aiMemory.count > 0,
                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                    border = BorderStroke(1.dp, TypeUI.Destructive.copy(alpha = 0.35f)),
                    colors = ButtonDefaults.outlinedButtonColors(contentColor = TypeUI.Destructive)
                ) {
                    Text("Очистить память ИИ")
                }
            }
        }
    }

    if (confirmClear) {
        AlertDialog(
            onDismissRequest = { confirmClear = false },
            containerColor = MaterialTheme.colorScheme.surface,
            title = { Text("Очистить память ИИ?", color = TypeUI.TextPrimary) },
            text = {
                Text(
                    "Все сохранённые факты и заметки в обеих зашифрованных копиях векторной базы будут удалены.",
                    color = TypeUI.TextSecondary
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        confirmClear = false
                        onClearMemory()
                    },
                    shape = RoundedCornerShape(TypeUI.RadiusPill)
                ) { Text("Очистить") }
            },
            dismissButton = {
                TextButton(onClick = { confirmClear = false }) { Text("Отмена") }
            }
        )
    }
}

@Composable
fun AiAssistantCard(
    ai: AiStatus,
    onApplyAi: (enabled: Boolean?, server: String?, wakeWord: String?) -> Unit
) {
    var serverText by remember(ai.server) { mutableStateOf(ai.server) }
    var wakeText by remember(ai.wakeWord) { mutableStateOf(ai.wakeWord) }
    val serverChanged = serverText.trim() != ai.server
    val wakeChanged = wakeText.trim() != ai.wakeWord

    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = MaterialTheme.colorScheme.surfaceVariant,
        contentPadding = PaddingValues(18.dp)
    ) {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            VoicePreferenceRow("Ассистент", "", ai.enabled) { enabled ->
                onApplyAi(enabled, null, null)
            }

            if (ai.error.isNotBlank()) {
                Text(ai.error, color = TypeUI.Destructive, fontSize = 13.sp)
            }

            OutlinedTextField(
                value = wakeText,
                onValueChange = { wakeText = it },
                label = { Text("Слово активации") },
                modifier = Modifier.fillMaxWidth(),
                singleLine = true
            )
            OutlinedTextField(
                value = serverText,
                onValueChange = { serverText = it },
                label = { Text("HTTPS-адрес AtriAI") },
                modifier = Modifier.fillMaxWidth(),
                singleLine = true
            )

            Button(
                onClick = {
                    onApplyAi(null, serverText.trim().takeIf { serverChanged }, wakeText.trim().takeIf { wakeChanged })
                },
                enabled = (serverChanged || wakeChanged) && (!serverChanged || serverText.trim().startsWith("https://")),
                shape = RoundedCornerShape(TypeUI.RadiusPill)
            ) {
                Text("Сохранить")
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun BluetoothCard(status: SpeakerStatus, onPair: () -> Unit, onHide: () -> Unit) {
    var requestedVisibility by remember { mutableStateOf<Boolean?>(null) }
    val accent = MaterialTheme.colorScheme.primary
    LaunchedEffect(requestedVisibility, status.btDiscoverable, status.btPairRemainingSec) {
        val requested = requestedVisibility ?: return@LaunchedEffect
        if (requested == status.btDiscoverable && (!requested || status.btPairRemainingSec > 0)) {
            requestedVisibility = null
        }
    }
    LaunchedEffect(requestedVisibility) {
        if (requestedVisibility != null) {
            delay(25_000)
            requestedVisibility = null
        }
    }
    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = MaterialTheme.colorScheme.surfaceVariant,
        contentPadding = PaddingValues(18.dp)
    ) {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            val title = when (requestedVisibility) {
                true -> "Открываем поиск…"
                false -> "Скрываем колонку…"
                null -> status.bluetoothVisibility
            }
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.Bluetooth,
                    tint = accent,
                    size = 38.dp,
                    iconSize = 20.dp
                )
                Text(
                    text = title,
                    color = TypeUI.TextPrimary,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold
                )
            }
            if (status.btAvailable) {
                Text(
                    text = "Текущие подключения сохраняются при скрытии колонки из поиска.",
                    color = TypeUI.TextSecondary,
                    fontSize = 13.sp,
                    lineHeight = 18.sp
                )
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(
                        enabled = requestedVisibility == null && status.btPairRemainingSec == 0,
                        onClick = {
                            requestedVisibility = true
                            onPair()
                        },
                        shape = RoundedCornerShape(TypeUI.RadiusPill)
                    ) {
                        Text("Сопряжение на 2 минуты")
                    }
                    if (status.btDiscoverable) {
                        OutlinedButton(
                            enabled = requestedVisibility == null,
                            onClick = {
                                requestedVisibility = false
                                onHide()
                            },
                            shape = RoundedCornerShape(TypeUI.RadiusPill),
                            border = BorderStroke(1.dp, TypeUI.Hairline)
                        ) { Text("Скрыть") }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun TimeAndTimezoneCard(
    localTime: String,
    timezone: String,
    onSyncNtp: () -> Unit,
    onSetTimezone: (String) -> Unit
) {
    val phoneTz = remember { TimeZone.getDefault().id }
    var customTz by remember(timezone) { mutableStateOf(timezone) }
    val accent = MaterialTheme.colorScheme.primary
    val presets = listOf(
        phoneTz,
        "Europe/Moscow",
        "Europe/Kaliningrad",
        "Asia/Yekaterinburg",
        "Asia/Novosibirsk",
        "Asia/Vladivostok",
        "UTC"
    ).distinct()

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
                    icon = Icons.Rounded.Schedule,
                    tint = accent,
                    size = 38.dp,
                    iconSize = 20.dp
                )
                Column {
                    Text(
                        text = "Время (NTP) и часовой пояс",
                        color = TypeUI.TextPrimary,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = "Часовой пояс: ${timezone.ifBlank { "UTC" }}",
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp
                    )
                }
            }
            if (localTime.isNotBlank()) {
                Text("Время на колонке: $localTime", color = TypeUI.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium)
            }
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                Button(
                    onClick = onSyncNtp,
                    shape = RoundedCornerShape(TypeUI.RadiusPill)
                ) {
                    Icon(Icons.Rounded.Sync, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Синхронизировать NTP")
                }
                if (phoneTz != timezone) {
                    AtriPillButton(
                        text = "Как на телефоне ($phoneTz)",
                        accentColor = accent,
                        onClick = { onSetTimezone(phoneTz) }
                    )
                }
            }
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                presets.forEach { tz ->
                    FilterChip(
                        selected = timezone == tz,
                        onClick = { onSetTimezone(tz) },
                        label = { Text(tz) }
                    )
                }
            }
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                OutlinedTextField(
                    value = customTz,
                    onValueChange = { customTz = it },
                    label = { Text("IANA зона (напр. Europe/Moscow)") },
                    modifier = Modifier.weight(1f),
                    singleLine = true
                )
                Button(
                    onClick = {
                        if (customTz.isNotBlank()) onSetTimezone(customTz.trim())
                    },
                    shape = RoundedCornerShape(TypeUI.RadiusPill)
                ) { Text("Задать") }
            }
        }
    }
}

@Composable
fun WifiCard(
    wifiConnected: Boolean,
    wifiSsid: String,
    wifiIp: String,
    canChangeNetwork: Boolean,
    onConnectWifi: (String, String) -> Unit
) {
    var ssid by remember(wifiSsid) { mutableStateOf(wifiSsid) }
    var pass by remember { mutableStateOf("") }
    val accent = MaterialTheme.colorScheme.primary

    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = MaterialTheme.colorScheme.surfaceVariant,
        contentPadding = PaddingValues(18.dp)
    ) {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.Wifi,
                    tint = accent,
                    size = 38.dp,
                    iconSize = 20.dp
                )
                Column {
                    Text(
                        text = "Сеть Wi-Fi",
                        color = TypeUI.TextPrimary,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = if (wifiConnected) "Подключено: $wifiSsid ($wifiIp)" else "Не подключено",
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp
                    )
                }
            }
            if (!canChangeNetwork) {
                Text(
                    text = "Подключитесь по Bluetooth для смены сети.",
                    color = TypeUI.TextSecondary,
                    fontSize = 13.sp
                )
                return@Column
            }
            OutlinedTextField(
                value = ssid,
                onValueChange = { ssid = it },
                label = { Text("SSID") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth()
            )
            OutlinedTextField(
                value = pass,
                onValueChange = { pass = it },
                label = { Text("Пароль") },
                visualTransformation = PasswordVisualTransformation(),
                singleLine = true,
                modifier = Modifier.fillMaxWidth()
            )
            Button(
                onClick = { onConnectWifi(ssid.trim(), pass) },
                enabled = ssid.trim().toByteArray(Charsets.UTF_8).size in 1..32 &&
                    (pass.isEmpty() || pass.toByteArray(Charsets.UTF_8).size in 8..63),
                shape = RoundedCornerShape(TypeUI.RadiusPill)
            ) { Text("Подключить Wi-Fi") }
        }
    }
}

private fun formatDuration(totalSecs: Int): String {
    val s = totalSecs.coerceAtLeast(0)
    val h = s / 3600
    val m = (s % 3600) / 60
    val sec = s % 60
    return when {
        h > 0 -> "${h}ч ${m}м"
        m > 0 -> "${m}м ${sec}с"
        else -> "${sec}с"
    }
}
