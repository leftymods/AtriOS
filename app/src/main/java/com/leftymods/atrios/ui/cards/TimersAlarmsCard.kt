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
                                color = if (active) MaterialTheme.colorScheme.onPrimary else TypeUI.TextSecondary,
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

internal fun formatDuration(totalSecs: Int): String {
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
