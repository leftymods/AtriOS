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
fun BluetoothCard(status: SpeakerStatus, onPair: () -> Unit, onHide: () -> Unit) {
    var requestedVisibility by remember { mutableStateOf<Boolean?>(null) }
    val accent = MaterialTheme.colorScheme.primary
    LaunchedEffect(requestedVisibility, status.btDiscoverable, status.btPairRemainingSec) {
        val requested = requestedVisibility ?: return@LaunchedEffect
        if (requested == status.btDiscoverable) {
            requestedVisibility = null
        }
    }
    LaunchedEffect(requestedVisibility) {
        if (requestedVisibility != null) {
            delay(10_000)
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

