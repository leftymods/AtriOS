package com.leftymods.atrios.ui

import android.bluetooth.BluetoothAdapter
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.BluetoothSearching
import androidx.compose.material.icons.rounded.DeleteOutline
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Sensors
import androidx.compose.material.icons.rounded.Speaker
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.leftymods.atrios.AtriBleScanner
import com.leftymods.atrios.AtriNearbySpeaker
import com.leftymods.atrios.model.SavedSpeaker
import com.leftymods.atrios.ui.theme.AppPalette
import com.leftymods.atrios.ui.theme.TypeUI

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddSpeakerSheet(
    palette: AppPalette,
    adapter: BluetoothAdapter?,
    hasBtPermissions: Boolean,
    savedSpeakers: List<SavedSpeaker>,
    isConnecting: Boolean,
    connStatusText: String,
    onRequestBtPermissions: () -> Unit,
    onConnectDiscovered: (mac: String, modelName: String) -> Unit,
    onForgetSpeaker: (String) -> Unit,
    onDismiss: () -> Unit
) {
    var nearbySpeakers by remember { mutableStateOf<List<AtriNearbySpeaker>>(emptyList()) }
    var scanError by remember { mutableStateOf<String?>(null) }
    var scanEpoch by remember { mutableIntStateOf(0) }
    var confirmRemoveSpeakerMac by remember { mutableStateOf<String?>(null) }

    DisposableEffect(hasBtPermissions, scanEpoch, adapter) {
        if (!hasBtPermissions) {
            nearbySpeakers = emptyList()
            scanError = null
            onDispose { }
        } else {
            scanError = null
            val bleScanner = AtriBleScanner(
                adapter = adapter,
                onDevicesChanged = { list -> nearbySpeakers = list },
                onScanError = { err -> scanError = err }
            )
            bleScanner.start()
            onDispose { bleScanner.stop() }
        }
    }

    val pulseTransition = rememberInfiniteTransition(label = "bleRadarPulse")
    val reducedMotion = rememberReducedMotion()
    val pulseScaleState = if (reducedMotion) {
        remember { mutableStateOf(1f) }
    } else {
        pulseTransition.animateFloat(
            initialValue = 0.88f,
            targetValue = 1.24f,
            animationSpec = infiniteRepeatable(
                animation = tween(1350, easing = FastOutSlowInEasing),
                repeatMode = RepeatMode.Reverse
            ),
            label = "pulseScale"
        )
    }
    val pulseScale = pulseScaleState.value
    val pulseAlphaState = if (reducedMotion) {
        remember { mutableStateOf(0.22f) }
    } else {
        pulseTransition.animateFloat(
            initialValue = 0.34f,
            targetValue = 0.08f,
            animationSpec = infiniteRepeatable(
                animation = tween(1350, easing = FastOutSlowInEasing),
                repeatMode = RepeatMode.Reverse
            ),
            label = "pulseAlpha"
        )
    }
    val pulseAlpha = pulseAlphaState.value

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        containerColor = palette.surfaceBg,
        dragHandle = null
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 18.dp, vertical = 18.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Добавить колонку",
                        color = TypeUI.TextPrimary,
                        fontSize = 20.sp,
                        fontWeight = FontWeight.Bold
                    )
                    Text(
                        text = "Первичная настройка по скрытому сигналу рядом",
                        color = TypeUI.TextSecondary,
                        fontSize = 12.sp
                    )
                }
                if (hasBtPermissions) {
                    IconButton(onClick = { scanEpoch++ }) {
                        Icon(
                            imageVector = Icons.Rounded.Refresh,
                            contentDescription = "Повторить поиск",
                            tint = palette.accent
                        )
                    }
                }
            }

            if (!hasBtPermissions) {
                AtriSurfaceCard(containerColor = palette.cardBg) {
                    Column(
                        modifier = Modifier.fillMaxWidth(),
                        verticalArrangement = Arrangement.spacedBy(10.dp)
                    ) {
                        Text(
                            text = "Нужен доступ к поиску устройств рядом",
                            color = TypeUI.TextPrimary,
                            fontWeight = FontWeight.SemiBold,
                            fontSize = 15.sp
                        )
                        Text(
                            text = "Приложение использует скрытый BLE-маяк колонки (без отображения в системном списке Bluetooth).",
                            color = TypeUI.TextSecondary,
                            fontSize = 13.sp
                        )
                        AtriPillButton(
                            text = "Разрешить поиск",
                            accentColor = palette.accent,
                            onClick = onRequestBtPermissions
                        )
                    }
                }
            } else {
                // Active radar status card
                AtriSurfaceCard(containerColor = palette.cardBg) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(14.dp)
                    ) {
                        Box(
                            modifier = Modifier.size(46.dp),
                            contentAlignment = Alignment.Center
                        ) {
                            Box(
                                modifier = Modifier
                                    .size(44.dp)
                                    .graphicsLayer {
                                        scaleX = pulseScale
                                        scaleY = pulseScale
                                    }
                                    .clip(CircleShape)
                                    .background(palette.accent.copy(alpha = pulseAlpha))
                            )
                            Surface(
                                modifier = Modifier.size(34.dp),
                                shape = CircleShape,
                                color = palette.accent.copy(alpha = 0.20f)
                            ) {
                                Box(contentAlignment = Alignment.Center) {
                                    if (isConnecting) {
                                        CircularProgressIndicator(
                                            modifier = Modifier.size(18.dp),
                                            strokeWidth = 2.dp,
                                            color = palette.accent
                                        )
                                    } else {
                                        Icon(
                                            imageVector = Icons.Rounded.Sensors,
                                            contentDescription = null,
                                            tint = palette.accent,
                                            modifier = Modifier.size(18.dp)
                                        )
                                    }
                                }
                            }
                        }
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = when {
                                    isConnecting -> connStatusText.ifBlank { "Подключение к колонке…" }
                                    !scanError.isNullOrBlank() -> scanError.orEmpty()
                                    nearbySpeakers.isNotEmpty() -> "Найдено рядом: ${nearbySpeakers.size}"
                                    else -> "Ищем AtriStation рядом…"
                                },
                                color = if (scanError != null) TypeUI.Destructive else TypeUI.TextPrimary,
                                fontWeight = FontWeight.SemiBold,
                                fontSize = 14.sp
                            )
                            Text(
                                text = "Колонка подаёт скрытый сигнал автоматически — поднесите телефон ближе.",
                                color = TypeUI.TextSecondary,
                                fontSize = 12.sp
                            )
                        }
                    }
                }

                // Discovered AtriOS speakers via stealth BLE beacon
                if (nearbySpeakers.isNotEmpty()) {
                    AtriSectionTitle(text = "Обнаружены рядом")
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        nearbySpeakers.forEach { spk ->
                            val signalLabel = when {
                                spk.rssi >= -62 -> "Отличный сигнал"
                                spk.rssi >= -76 -> "Хороший сигнал"
                                else -> "Слабый сигнал"
                            }
                            AtriSurfaceCard(
                                containerColor = palette.cardBg,
                                contentPadding = PaddingValues(14.dp)
                            ) {
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .clickable(enabled = !isConnecting) {
                                            onConnectDiscovered(spk.mac, spk.modelName)
                                        },
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(12.dp)
                                ) {
                                    AtriIconBadge(
                                        icon = Icons.Rounded.Speaker,
                                        tint = palette.accent,
                                        size = 42.dp,
                                        iconSize = 20.dp
                                    )
                                    Column(modifier = Modifier.weight(1f)) {
                                        Text(
                                            text = spk.modelName,
                                            color = TypeUI.TextPrimary,
                                            fontWeight = FontWeight.SemiBold,
                                            fontSize = 15.sp,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis
                                        )
                                        Text(
                                            text = "$signalLabel (${spk.rssi} дБм) • ${spk.mac.takeLast(8)}",
                                            color = TypeUI.TextSecondary,
                                            fontSize = 12.sp,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis
                                        )
                                    }
                                    AtriPillButton(
                                        text = if (isConnecting) "…" else "Настроить",
                                        accentColor = palette.accent,
                                        onClick = {
                                            if (!isConnecting) onConnectDiscovered(spk.mac, spk.modelName)
                                        }
                                    )
                                }
                            }
                        }
                    }
                } else if (scanError == null) {
                    Surface(
                        modifier = Modifier.fillMaxWidth(),
                        shape = RoundedCornerShape(TypeUI.RadiusCard),
                        color = palette.cardBg.copy(alpha = 0.65f),
                        border = BorderStroke(1.dp, TypeUI.Hairline)
                    ) {
                        Row(
                            modifier = Modifier.padding(14.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(10.dp)
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.BluetoothSearching,
                                contentDescription = null,
                                tint = TypeUI.TextSecondary,
                                modifier = Modifier.size(20.dp)
                            )
                            Text(
                                text = "Включите колонку в розетку — она появится здесь автоматически, не отображаясь в обычных настройках Bluetooth.",
                                color = TypeUI.TextSecondary,
                                fontSize = 12.sp,
                                lineHeight = 17.sp
                            )
                        }
                    }
                }
            }

            if (savedSpeakers.isNotEmpty()) {
                AtriSectionTitle(
                    text = "Уже в доме",
                    modifier = Modifier.padding(top = 4.dp)
                )
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    savedSpeakers.forEach { spk ->
                        AtriSurfaceCard(
                            containerColor = palette.cardBg,
                            contentPadding = PaddingValues(horizontal = 14.dp, vertical = 10.dp)
                        ) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(10.dp)
                            ) {
                                AtriIconBadge(
                                    icon = Icons.Rounded.Speaker,
                                    tint = palette.accent,
                                    size = 36.dp,
                                    iconSize = 18.dp
                                )
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(
                                        text = spk.name.ifBlank { spk.model.ifBlank { "AtriStation" } },
                                        color = TypeUI.TextPrimary,
                                        fontWeight = FontWeight.Medium,
                                        fontSize = 14.sp,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                    Text(
                                        text = spk.mac,
                                        color = TypeUI.TextSecondary,
                                        fontSize = 11.sp
                                    )
                                }
                                IconButton(onClick = { confirmRemoveSpeakerMac = spk.mac }) {
                                    Icon(
                                        imageVector = Icons.Rounded.DeleteOutline,
                                        contentDescription = "Удалить",
                                        tint = TypeUI.Destructive
                                    )
                                }
                            }
                        }
                    }
                }
            }

            Spacer(Modifier.height(6.dp))
        }
    }

    val pendingRemoveSpeakerMac = confirmRemoveSpeakerMac
    if (pendingRemoveSpeakerMac != null) {
        ConfirmDestructiveDialog(
            title = "Удалить колонку?",
            message = "Колонка будет удалена из списка. Подключить её можно будет заново.",
            confirmText = "Удалить",
            onConfirm = {
                onForgetSpeaker(pendingRemoveSpeakerMac)
                confirmRemoveSpeakerMac = null
            },
            onDismiss = { confirmRemoveSpeakerMac = null }
        )
    }
}
