package com.leftymods.atrios.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Home
import androidx.compose.material.icons.rounded.Router
import androidx.compose.material.icons.rounded.Sync
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

data class SmartHomeDeviceItem(
    val id: String,
    val name: String,
    val state: String,
    val origin: String // "speaker_zigbee" | "home_assistant"
)

data class EdgeAutomationUi(
    val id: String,
    val title: String,
    val description: String,
    val enabled: Boolean
)

/**
 * Unified Smart Home section combining speaker-paired Telink Zigbee devices (`zb:0x...`)
 * and Home Assistant entities (`ha:...`) with bidirectional sync controls, NCP diagnostics,
 * and offline edge-automation presets.
 */
@Composable
fun SmartHomeSection(
    zigbeeChip: String = "Telink NCP (/dev/ttyAML2)",
    zigbeeReady: Boolean = false,
    haConnected: Boolean = false,
    permitJoinActive: Boolean = false,
    devices: List<SmartHomeDeviceItem> = emptyList(),
    automations: List<EdgeAutomationUi> = listOf(
        EdgeAutomationUi("night_motion_ring", "Ночная подсветка по движению", "Датчик движения → мягкий свет кольца /dev/fb2 ночью", false),
        EdgeAutomationUi("door_voice_alert", "Оповещение об открытии двери", "Дверь/окно → голос + пауза музыки", false),
        EdgeAutomationUi("zigbee_knob_control", "Кнопка / крутилка Zigbee", "Громкость, пауза, «Моя волна» и режим света", false)
    ),
    onPermitJoin: () -> Unit = {},
    onSyncNow: () -> Unit = {},
    onCheckNcpFirmware: () -> Unit = {},
    onToggleAutomation: (id: String, enabled: Boolean) -> Unit = { _, _ -> },
    modifier: Modifier = Modifier
) {
    Column(
        modifier = modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        // 1. Coordinator & HA Sync Status Card
        AtriSurfaceCard(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Rounded.Router, contentDescription = null, tint = Color(0xFF3B82F6))
                    Spacer(Modifier.width(8.dp))
                    Text("Умный дом · Zigbee ↔ HA", color = Color.White, fontWeight = FontWeight.SemiBold, fontSize = 16.sp)
                }
                Text(
                    text = "Чип: $zigbeeChip · ${if (zigbeeReady) "готов" else "загрузчик / ожидание"}",
                    color = Color(0xFFB0B8C5),
                    fontSize = 13.sp
                )
                Text(
                    text = "Home Assistant: ${if (haConnected) "синхронизация активна (двусторонняя)" else "не подключён"}",
                    color = if (haConnected) Color(0xFF4ADE80) else Color(0xFFB0B8C5),
                    fontSize = 13.sp
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = onPermitJoin) {
                        Text(if (permitJoinActive) "Поиск идёт..." else "Добавить Zigbee")
                    }
                    OutlinedButton(onClick = onSyncNow) {
                        Icon(Icons.Rounded.Sync, contentDescription = null)
                        Spacer(Modifier.width(4.dp))
                        Text("Синхро")
                    }
                }
                OutlinedButton(onClick = onCheckNcpFirmware, modifier = Modifier.fillMaxWidth()) {
                    Text("Проверить gateway.ybl (SHA-256)")
                }
            }
        }

        // 2. Unified Devices (Zigbee + Home Assistant)
        AtriSurfaceCard(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Rounded.Home, contentDescription = null, tint = Color(0xFF3B82F6))
                    Spacer(Modifier.width(8.dp))
                    Text("Устройства (${devices.size})", color = Color.White, fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
                }
                if (devices.isEmpty()) {
                    Text(
                        "Устройств пока нет. Сопряжённые с колонкой Zigbee-датчики появятся здесь и в Home Assistant автоматически.",
                        color = Color(0xFF9AA3B2),
                        fontSize = 13.sp
                    )
                } else {
                    devices.forEach { d ->
                        val src = if (d.origin == "speaker_zigbee") "Zigbee" else "HA"
                        Row(
                            modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text(d.name, color = Color.White, fontSize = 14.sp, fontWeight = FontWeight.Medium)
                                Text("$src · ${d.id}", color = Color(0xFF8C96A6), fontSize = 11.sp)
                            }
                            Text(d.state, color = Color(0xFF3B82F6), fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                        }
                    }
                }
            }
        }

        // 3. Offline Edge Automations
        AtriSurfaceCard(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Локальные сценарии (без интернета)", color = Color.White, fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
                automations.forEach { auto ->
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(auto.title, color = Color.White, fontSize = 14.sp)
                            Text(auto.description, color = Color(0xFF9AA3B2), fontSize = 12.sp)
                        }
                        Spacer(Modifier.width(8.dp))
                        Switch(checked = auto.enabled, onCheckedChange = { onToggleAutomation(auto.id, it) })
                    }
                }
            }
        }
        Spacer(Modifier.height(4.dp))
    }
}
