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

