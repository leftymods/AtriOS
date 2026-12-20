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
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Home
import androidx.compose.material.icons.rounded.Router
import androidx.compose.material.icons.rounded.Sync
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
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

data class SmartHomeScenarioUi(
    val id: String,
    val title: String,
    val trigger: String,
    val action: String,
    val mode: String, // "offline" | "online"
    val enabled: Boolean
)

/**
 * Unified Smart Home section combining speaker-paired Telink Zigbee devices (`zb:0x...`)
 * and Home Assistant entities (`ha:...`) with bidirectional sync controls, NCP diagnostics,
 * and fully configurable OFFLINE & ONLINE scenarios.
 */
@Composable
fun SmartHomeSection(
    zigbeeChip: String = "Telink NCP (/dev/ttyAML2)",
    zigbeeReady: Boolean = false,
    haConnected: Boolean = false,
    permitJoinActive: Boolean = false,
    devices: List<SmartHomeDeviceItem> = emptyList(),
    scenarios: List<SmartHomeScenarioUi> = listOf(
        SmartHomeScenarioUi("night_motion_ring", "Ночная подсветка по движению", "Датчик движения", "Мягкий свет кольца /dev/fb2", "offline", false),
        SmartHomeScenarioUi("door_voice_alert", "Оповещение об открытии двери", "Дверь/окно открыты", "Голос + пауза музыки", "offline", false),
        SmartHomeScenarioUi("zigbee_knob_control", "Кнопка / крутилка Zigbee", "Нажатие / поворот", "Громкость, пауза, «Моя волна»", "offline", false),
        SmartHomeScenarioUi("ha_evening_scene", "Вечерняя сцена HA", "По времени 21:00", "Включить сцену HA + тихий режим", "online", false)
    ),
    onPermitJoin: () -> Unit = {},
    onSyncNow: () -> Unit = {},
    onCheckNcpFirmware: () -> Unit = {},
    onToggleScenario: (id: String, enabled: Boolean) -> Unit = { _, _ -> },
    onAddScenario: (SmartHomeScenarioUi) -> Unit = {},
    onDeleteScenario: (id: String) -> Unit = {},
    modifier: Modifier = Modifier
) {
    var showAddDialog by remember { mutableStateOf(false) }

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

        // 3. Configurable Offline & Online Scenarios
        AtriSurfaceCard(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text("Сценарии (офлайн и онлайн)", color = Color.White, fontWeight = FontWeight.SemiBold, fontSize = 15.sp)
                    OutlinedButton(onClick = { showAddDialog = true }) {
                        Icon(Icons.Rounded.Add, contentDescription = null)
                        Spacer(Modifier.width(4.dp))
                        Text("Новый")
                    }
                }
                scenarios.forEach { sc ->
                    val modeLabel = if (sc.mode == "online") "Онлайн" else "Офлайн"
                    val modeColor = if (sc.mode == "online") Color(0xFF3B82F6) else Color(0xFF4ADE80)
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                Text(sc.title, color = Color.White, fontSize = 14.sp, fontWeight = FontWeight.Medium)
                                Text(modeLabel, color = modeColor, fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
                            }
                            Text("${sc.trigger} → ${sc.action}", color = Color(0xFF9AA3B2), fontSize = 12.sp)
                        }
                        IconButton(onClick = { onDeleteScenario(sc.id) }) {
                            Icon(Icons.Rounded.Delete, contentDescription = "Удалить", tint = Color(0xFF8C96A6))
                        }
                        Switch(checked = sc.enabled, onCheckedChange = { onToggleScenario(sc.id, it) })
                    }
                }
            }
        }
        Spacer(Modifier.height(4.dp))
    }

    if (showAddDialog) {
        var title by remember { mutableStateOf("") }
        var trigger by remember { mutableStateOf("Датчик движения") }
        var action by remember { mutableStateOf("Мягкий свет кольца /dev/fb2") }
        var mode by remember { mutableStateOf("offline") }

        AlertDialog(
            onDismissRequest = { showAddDialog = false },
            title = { Text("Новый сценарий") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        FilterChip(
                            selected = mode == "offline",
                            onClick = { mode = "offline" },
                            label = { Text("Офлайн (колонка)") }
                        )
                        FilterChip(
                            selected = mode == "online",
                            onClick = { mode = "online" },
                            label = { Text("Онлайн (HA / ИИ)") }
                        )
                    }
                    OutlinedTextField(
                        value = title,
                        onValueChange = { title = it },
                        label = { Text("Название") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                    OutlinedTextField(
                        value = trigger,
                        onValueChange = { trigger = it },
                        label = { Text("Условие (триггер)") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                    OutlinedTextField(
                        value = action,
                        onValueChange = { action = it },
                        label = { Text("Действие") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                }
            },
            confirmButton = {
                Button(
                    enabled = title.isNotBlank() && trigger.isNotBlank() && action.isNotBlank(),
                    onClick = {
                        onAddScenario(
                            SmartHomeScenarioUi(
                                id = "sc_${System.currentTimeMillis()}",
                                title = title.trim(),
                                trigger = trigger.trim(),
                                action = action.trim(),
                                mode = mode,
                                enabled = true
                            )
                        )
                        showAddDialog = false
                    }
                ) { Text("Создать") }
            },
            dismissButton = {
                TextButton(onClick = { showAddDialog = false }) { Text("Отмена") }
            }
        )
    }
}
