package com.leftymods.atrios.ui

import androidx.compose.foundation.BorderStroke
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
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.BluetoothSearching
import androidx.compose.material.icons.rounded.Extension
import androidx.compose.material.icons.rounded.Palette
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.Speaker
import androidx.compose.material.icons.rounded.Timer
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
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
    data object AddCard : HomeDeviceSlot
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
    timersCount: Int,
    servicesConnectedCount: Int,
    onOpenSpeaker: (SavedSpeaker) -> Unit,
    onToggleConnectSpeaker: (SavedSpeaker) -> Unit,
    onOpenActiveSpeaker: () -> Unit,
    onOpenAddSpeaker: () -> Unit,
    onOpenAppSettings: () -> Unit,
    onOpenTimers: () -> Unit,
    onOpenServices: () -> Unit,
    onOpenPalette: () -> Unit,
    modifier: Modifier = Modifier
) {
    val hasUnlistedActive = connectedMac != null &&
        savedSpeakers.none { it.mac.equals(connectedMac, ignoreCase = true) }

    val deviceRows = remember(savedSpeakers, hasUnlistedActive) {
        if (savedSpeakers.isEmpty() && !hasUnlistedActive) {
            emptyList()
        } else {
            buildList<HomeDeviceSlot> {
                if (hasUnlistedActive) {
                    add(HomeDeviceSlot.ActiveVirtual)
                }
                savedSpeakers.forEach { add(HomeDeviceSlot.Saved(it)) }
                add(HomeDeviceSlot.AddCard)
            }.chunked(2)
        }
    }

    val headerSubtitle = when {
        connectedMac != null -> "Подключена: ${activeSpeakerName.ifBlank { "Яндекс Станция" }}"
        savedSpeakers.isEmpty() -> "Добавьте первую колонку"
        else -> "${savedSpeakers.size} устр."
    }

    val speakersChipCount = savedSpeakers.size + if (hasUnlistedActive) 1 else 0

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
                    Spacer(modifier = Modifier.height(2.dp))
                    Text(
                        text = headerSubtitle,
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
                Row(
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    HomeHeaderIconButton(
                        icon = Icons.Rounded.Settings,
                        contentDescription = "Настройки приложения",
                        palette = palette,
                        onClick = onOpenAppSettings
                    )
                    HomeHeaderIconButton(
                        icon = Icons.Rounded.Add,
                        contentDescription = "Добавить колонку",
                        palette = palette,
                        onClick = onOpenAddSpeaker
                    )
                }
            }
        }

        item(key = "home_quick_chips") {
            LazyRow(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                item(key = "chip_speakers") {
                    HomeCategoryChip(
                        icon = Icons.Rounded.Speaker,
                        iconTint = palette.accent,
                        title = "Колонки",
                        subtitle = "$speakersChipCount устр.",
                        palette = palette,
                        onClick = {
                            if (connectedMac != null) onOpenActiveSpeaker() else onOpenAddSpeaker()
                        }
                    )
                }
                item(key = "chip_timers") {
                    HomeCategoryChip(
                        icon = Icons.Rounded.Timer,
                        iconTint = if (timersCount > 0) palette.accent else TypeUI.TextPrimary,
                        title = "Таймеры",
                        subtitle = if (timersCount > 0) "$timersCount акт." else "Нет акт.",
                        palette = palette,
                        onClick = onOpenTimers
                    )
                }
                item(key = "chip_services") {
                    HomeCategoryChip(
                        icon = Icons.Rounded.Extension,
                        iconTint = if (servicesConnectedCount > 0) palette.accent else TypeUI.TextPrimary,
                        title = "Сервисы",
                        subtitle = "$servicesConnectedCount подкл.",
                        palette = palette,
                        onClick = onOpenServices
                    )
                }
                item(key = "chip_palette") {
                    HomeCategoryChip(
                        icon = Icons.Rounded.Palette,
                        iconTint = palette.accent,
                        title = "Тема",
                        subtitle = palette.label,
                        palette = palette,
                        onClick = onOpenPalette
                    )
                }
            }
        }

        item(key = "home_devices_title") {
            AtriSectionTitle(text = "Устройства")
        }

        if (savedSpeakers.isEmpty() && connectedMac == null) {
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
                            is HomeDeviceSlot.Saved -> "saved_${slot.speaker.mac}"
                            HomeDeviceSlot.ActiveVirtual -> "active_virtual"
                            HomeDeviceSlot.AddCard -> "add_card"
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
                                val isOnline = connectedMac != null &&
                                    speaker.mac.equals(connectedMac, ignoreCase = true)
                                val isConnectingThis = isConnecting &&
                                    connectingMac != null &&
                                    speaker.mac.equals(connectingMac, ignoreCase = true)

                                val statusText = when {
                                    isOnline && activeSpeakerPlaying -> "Играет • $activeSpeakerVolume%"
                                    isOnline ->
                                        if (activeSpeakerRoom.isNotBlank()) "$activeSpeakerRoom • В сети"
                                        else "В сети • $activeSpeakerVolume%"
                                    isConnectingThis -> "Подключение..."
                                    else -> "Не в сети"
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
                                    activeSpeakerRoom.isNotBlank() -> "$activeSpeakerRoom • В сети"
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

                            HomeDeviceSlot.AddCard -> {
                                HomeAddSpeakerCard(
                                    palette = palette,
                                    onClick = onOpenAddSpeaker,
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
private fun HomeCategoryChip(
    icon: ImageVector,
    iconTint: Color,
    title: String,
    subtitle: String,
    palette: AppPalette,
    onClick: () -> Unit
) {
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(18.dp),
        color = palette.cardBg,
        border = BorderStroke(1.dp, TypeUI.Hairline)
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = iconTint,
                modifier = Modifier.size(20.dp)
            )
            Column {
                Text(
                    text = title,
                    color = TypeUI.TextPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                Text(
                    text = subtitle,
                    color = TypeUI.TextSecondary,
                    fontSize = 12.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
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
        modifier = modifier.height(152.dp),
        shape = RoundedCornerShape(20.dp),
        color = if (isOnline) palette.cardHighBg else palette.cardBg,
        border = BorderStroke(
            width = 1.dp,
            color = if (isOnline) palette.accent.copy(alpha = 0.45f) else TypeUI.Hairline
        )
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(14.dp),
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
                            modifier = Modifier.size(34.dp),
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
                            modifier = Modifier.size(34.dp),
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
                            modifier = Modifier.size(34.dp),
                            shape = CircleShape,
                            color = TypeUI.Destructive.copy(alpha = 0.14f)
                        ) {
                            Box(
                                modifier = Modifier.fillMaxSize(),
                                contentAlignment = Alignment.Center
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.BluetoothSearching,
                                    contentDescription = "Подключить колонку",
                                    tint = TypeUI.Destructive,
                                    modifier = Modifier.size(17.dp)
                                )
                            }
                        }
                    }
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    text = title,
                    color = TypeUI.TextPrimary,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold,
                    lineHeight = 19.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
                Text(
                    text = statusText,
                    color = if (isOnline) palette.accent else TypeUI.TextSecondary,
                    fontSize = 12.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}

@Composable
private fun HomeAddSpeakerCard(
    palette: AppPalette,
    onClick: () -> Unit,
    modifier: Modifier = Modifier
) {
    Surface(
        onClick = onClick,
        modifier = modifier.height(152.dp),
        shape = RoundedCornerShape(20.dp),
        color = palette.cardBg.copy(alpha = 0.7f),
        border = BorderStroke(1.dp, TypeUI.Hairline)
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(14.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center
        ) {
            AtriIconBadge(
                icon = Icons.Rounded.Add,
                tint = palette.accent,
                size = 42.dp,
                iconSize = 22.dp
            )
            Spacer(modifier = Modifier.height(10.dp))
            Text(
                text = "Добавить\nколонку",
                color = TypeUI.TextSecondary,
                fontSize = 14.sp,
                fontWeight = FontWeight.Medium,
                lineHeight = 18.sp,
                textAlign = TextAlign.Center
            )
        }
    }
}
