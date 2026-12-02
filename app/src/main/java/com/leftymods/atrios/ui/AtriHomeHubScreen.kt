package com.leftymods.atrios.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.BluetoothSearching
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material.icons.rounded.Speaker
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.leftymods.atrios.model.SavedSpeaker
import com.leftymods.atrios.ui.theme.AppPalette
import com.leftymods.atrios.ui.theme.TypeUI

private sealed interface HomeDeviceSlot {
    data class Saved(val speaker: SavedSpeaker) : HomeDeviceSlot
    data object ActiveVirtual : HomeDeviceSlot
}

@Composable
fun AtriHomeHubScreen(
    palette: AppPalette,
    savedSpeakers: List<SavedSpeaker>,
    connectedMac: String?,
    connectingMac: String?,
    isConnecting: Boolean,
    activeSpeakerName: String,
    activeSpeakerRoom: String,
    activeSpeakerVolume: Int,
    activeSpeakerPlaying: Boolean,
    activeSpeakerTrack: String,
    onOpenSpeaker: (SavedSpeaker) -> Unit,
    onToggleConnectSpeaker: (SavedSpeaker) -> Unit,
    onOpenActiveSpeaker: () -> Unit,
    onOpenAddSpeaker: () -> Unit,
    modifier: Modifier = Modifier
) {
    val dedupedSpeakers = remember(savedSpeakers) {
        savedSpeakers.distinctBy { it.mac.trim().uppercase() }
    }
    val showActiveVirtual = dedupedSpeakers.isEmpty() && connectedMac != null

    val deviceRows = remember(dedupedSpeakers, showActiveVirtual) {
        when {
            showActiveVirtual -> listOf(listOf(HomeDeviceSlot.ActiveVirtual))
            dedupedSpeakers.isEmpty() -> emptyList()
            else -> dedupedSpeakers.map<SavedSpeaker, HomeDeviceSlot> { HomeDeviceSlot.Saved(it) }.chunked(2)
        }
    }

    val headerSubtitle = when {
        connectedMac != null -> "Подключена: ${activeSpeakerName.ifBlank { "Яндекс Станция" }}"
        isConnecting -> "Ищем колонку…"
        dedupedSpeakers.isNotEmpty() -> "Выберите колонку для управления"
        else -> "Нажмите +, чтобы добавить колонку"
    }

    LazyColumn(
        modifier = modifier
            .fillMaxSize()
            .statusBarsPadding(),
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 110.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp)
    ) {
        item(key = "home_header") {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Мой дом",
                        color = TypeUI.TextPrimary,
                        fontSize = 28.sp,
                        fontWeight = FontWeight.Bold,
                        letterSpacing = (-0.5).sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    Spacer(modifier = Modifier.height(3.dp))
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        if (connectedMac != null) {
                            Box(
                                modifier = Modifier
                                    .size(7.dp)
                                    .clip(CircleShape)
                                    .background(Color(0xFF4ADE80))
                            )
                        }
                        Text(
                            text = headerSubtitle,
                            color = if (connectedMac != null) TypeUI.TextPrimary.copy(alpha = 0.85f) else TypeUI.TextSecondary,
                            fontSize = 13.sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                }
                HomeHeaderIconButton(
                    icon = Icons.Rounded.Add,
                    contentDescription = "Добавить колонку",
                    palette = palette,
                    onClick = onOpenAddSpeaker
                )
            }
        }

        item(key = "home_devices_title") {
            AtriSectionTitle(text = "Устройства")
        }

        if (dedupedSpeakers.isEmpty() && connectedMac == null) {
            item(key = "home_devices_empty") {
                AtriSurfaceCard(
                    containerColor = palette.cardBg,
                    contentPadding = PaddingValues(horizontal = 20.dp, vertical = 24.dp)
                ) {
                    Column(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(10.dp)
                    ) {
                        AtriIconBadge(
                            icon = Icons.Rounded.Speaker,
                            tint = palette.accent,
                            size = 48.dp,
                            iconSize = 24.dp
                        )
                        Text(
                            text = "Нет добавленных колонок",
                            color = TypeUI.TextPrimary,
                            fontSize = 16.sp,
                            fontWeight = FontWeight.SemiBold,
                            textAlign = TextAlign.Center
                        )
                        Text(
                            text = "Подключите Станцию по Bluetooth или через интернет, чтобы управлять ею из приложения.",
                            color = TypeUI.TextSecondary,
                            fontSize = 13.sp,
                            lineHeight = 18.sp,
                            textAlign = TextAlign.Center
                        )
                        Spacer(modifier = Modifier.height(2.dp))
                        AtriPillButton(
                            text = "Добавить колонку",
                            accentColor = palette.accent,
                            onClick = onOpenAddSpeaker
                        )
                    }
                }
            }
        } else {
            items(
                items = deviceRows,
                key = { row ->
                    row.joinToString("_") { slot ->
                        when (slot) {
                            is HomeDeviceSlot.Saved -> "saved_${slot.speaker.mac.trim().uppercase()}"
                            HomeDeviceSlot.ActiveVirtual -> "active_virtual"
                        }
                    }
                }
            ) { row ->
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    row.forEach { slot ->
                        when (slot) {
                            is HomeDeviceSlot.Saved -> {
                                val speaker = slot.speaker
                                val isOnline = connectedMac != null && (
                                    speaker.mac.equals(connectedMac, ignoreCase = true) ||
                                        (connectedMac == "__active__" && dedupedSpeakers.firstOrNull()?.mac.equals(speaker.mac, ignoreCase = true))
                                    )
                                val isConnectingThis = isConnecting &&
                                    connectingMac != null &&
                                    speaker.mac.equals(connectingMac, ignoreCase = true)

                                val statusText = when {
                                    isOnline && activeSpeakerPlaying -> "Играет • $activeSpeakerVolume%"
                                    isOnline -> "В сети • $activeSpeakerVolume%"
                                    isConnectingThis -> "Ищем колонку…"
                                    else -> "Нажмите, чтобы подключить"
                                }

                                HomeSpeakerCard(
                                    title = speaker.name.ifBlank { "Яндекс Станция" },
                                    statusText = statusText,
                                    isOnline = isOnline,
                                    isConnectingThis = isConnectingThis,
                                    palette = palette,
                                    onCardClick = { onOpenSpeaker(speaker) },
                                    onActionClick = { onToggleConnectSpeaker(speaker) },
                                    modifier = Modifier.weight(1f)
                                )
                            }

                            HomeDeviceSlot.ActiveVirtual -> {
                                val statusText = when {
                                    activeSpeakerPlaying -> "Играет • $activeSpeakerVolume%"
                                    else -> "В сети • $activeSpeakerVolume%"
                                }
                                HomeSpeakerCard(
                                    title = activeSpeakerName.ifBlank { "Яндекс Станция" },
                                    statusText = statusText,
                                    isOnline = true,
                                    isConnectingThis = false,
                                    palette = palette,
                                    onCardClick = onOpenActiveSpeaker,
                                    onActionClick = onOpenActiveSpeaker,
                                    modifier = Modifier.weight(1f)
                                )
                            }
                        }
                    }
                    if (row.size == 1) {
                        Spacer(modifier = Modifier.weight(1f))
                    }
                }
            }
        }
    }
}

@Composable
private fun HomeHeaderIconButton(
    icon: ImageVector,
    contentDescription: String,
    palette: AppPalette,
    onClick: () -> Unit
) {
    Surface(
        onClick = onClick,
        modifier = Modifier.size(40.dp),
        shape = CircleShape,
        color = palette.cardBg,
        border = BorderStroke(1.dp, TypeUI.Hairline)
    ) {
        Box(
            modifier = Modifier.fillMaxSize(),
            contentAlignment = Alignment.Center
        ) {
            Icon(
                imageVector = icon,
                contentDescription = contentDescription,
                tint = TypeUI.TextPrimary,
                modifier = Modifier.size(20.dp)
            )
        }
    }
}

@Composable
private fun HomeSpeakerCard(
    title: String,
    statusText: String,
    isOnline: Boolean,
    isConnectingThis: Boolean,
    palette: AppPalette,
    onCardClick: () -> Unit,
    onActionClick: () -> Unit,
    modifier: Modifier = Modifier
) {
    Surface(
        onClick = onCardClick,
        modifier = modifier.height(160.dp),
        shape = RoundedCornerShape(22.dp),
        color = if (isOnline) palette.cardHighBg else palette.cardBg,
        border = BorderStroke(
            width = 1.dp,
            color = if (isOnline) palette.accent.copy(alpha = 0.5f) else TypeUI.Hairline
        )
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(16.dp),
            verticalArrangement = Arrangement.SpaceBetween
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.Top
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.Speaker,
                    tint = if (isOnline) palette.accent else TypeUI.TextSecondary,
                    size = 42.dp,
                    iconSize = 22.dp
                )
                when {
                    isConnectingThis -> {
                        Surface(
                            modifier = Modifier.size(36.dp),
                            shape = CircleShape,
                            color = palette.accent.copy(alpha = 0.14f)
                        ) {
                            Box(
                                modifier = Modifier.fillMaxSize(),
                                contentAlignment = Alignment.Center
                            ) {
                                CircularProgressIndicator(
                                    modifier = Modifier.size(16.dp),
                                    strokeWidth = 2.dp,
                                    color = palette.accent
                                )
                            }
                        }
                    }

                    isOnline -> {
                        Surface(
                            onClick = onActionClick,
                            modifier = Modifier.size(36.dp),
                            shape = CircleShape,
                            color = palette.accent.copy(alpha = 0.18f)
                        ) {
                            Box(
                                modifier = Modifier.fillMaxSize(),
                                contentAlignment = Alignment.Center
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.PowerSettingsNew,
                                    contentDescription = "Отключить колонку",
                                    tint = palette.accent,
                                    modifier = Modifier.size(18.dp)
                                )
                            }
                        }
                    }

                    else -> {
                        Surface(
                            onClick = onActionClick,
                            modifier = Modifier.size(36.dp),
                            shape = CircleShape,
                            color = palette.cardHighBg,
                            border = BorderStroke(1.dp, TypeUI.Hairline)
                        ) {
                            Box(
                                modifier = Modifier.fillMaxSize(),
                                contentAlignment = Alignment.Center
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.BluetoothSearching,
                                    contentDescription = "Подключить колонку",
                                    tint = palette.accent,
                                    modifier = Modifier.size(17.dp)
                                )
                            }
                        }
                    }
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
                Text(
                    text = title,
                    color = TypeUI.TextPrimary,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold,
                    lineHeight = 19.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    if (isOnline) {
                        Box(
                            modifier = Modifier
                                .size(8.dp)
                                .clip(CircleShape)
                                .background(Color(0xFF4ADE80))
                        )
                    }
                    Text(
                        text = statusText,
                        color = if (isOnline) TypeUI.TextPrimary.copy(alpha = 0.88f) else TypeUI.TextSecondary,
                        fontSize = 12.sp,
                        fontWeight = if (isOnline) FontWeight.Medium else FontWeight.Normal,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }
        }
    }
}
