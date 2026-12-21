package com.leftymods.atrios.ui

import android.graphics.SurfaceTexture
import android.media.MediaPlayer
import android.net.Uri
import android.view.TextureView
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.GraphicEq
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material.icons.rounded.Speaker
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material.icons.rounded.WifiOff
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.material.icons.rounded.Router
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import com.leftymods.atrios.R
import com.leftymods.atrios.model.SavedSpeaker
import com.leftymods.atrios.ui.theme.AppPalette
import com.leftymods.atrios.ui.theme.TypeUI

private const val UNASSIGNED_ROOM = "Без комнаты"

private sealed interface HomeDeviceSlot {
    data class Saved(val speaker: SavedSpeaker) : HomeDeviceSlot
    data object ActiveVirtual : HomeDeviceSlot
}

private data class HomeDeviceItem(
    val key: String,
    val slot: HomeDeviceSlot,
    val title: String,
    val room: String,
    val isOnline: Boolean,
    val isConnectingThis: Boolean,
    val statusText: String
)

private data class HomeRoomSection(
    val roomName: String,
    val rows: List<List<HomeDeviceItem>>
)

@OptIn(ExperimentalMaterial3Api::class)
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
    hasZigbeeSpeakerOnline: Boolean = false,
    modifier: Modifier = Modifier
) {
    val dedupedSpeakers = remember(savedSpeakers) {
        savedSpeakers.distinctBy { it.mac.trim().uppercase() }
    }
    val showActiveVirtual = dedupedSpeakers.isEmpty() && connectedMac != null
    val cleanActiveRoom = activeSpeakerRoom.trim()

    // Remember the last known room per speaker so offline cards don't lose it.
    val rememberedRoomsState = remember { mutableStateOf<Map<String, String>>(emptyMap()) }
    LaunchedEffect(cleanActiveRoom, connectedMac) {
        val mac = connectedMac.orEmpty()
        if (cleanActiveRoom.isNotBlank() && mac.isNotBlank() && mac != "__active__") {
            val k = mac.trim().uppercase()
            if (rememberedRoomsState.value[k] != cleanActiveRoom) {
                rememberedRoomsState.value = rememberedRoomsState.value + (k to cleanActiveRoom)
            }
        }
    }
    val rememberedRooms = rememberedRoomsState.value
    var showZigbeeSheet by remember { mutableStateOf(false) }
    var showPlusMenu by remember { mutableStateOf(false) }
    var smartHomeScenarios by remember {
        mutableStateOf(
            listOf(
                SmartHomeScenarioUi("night_motion_ring", "Ночная подсветка по движению", "Датчик движения", "Мягкий свет кольца /dev/fb2", "offline", false),
                SmartHomeScenarioUi("door_voice_alert", "Оповещение об открытии двери", "Дверь/окно открыты", "Голос + пауза музыки", "offline", false),
                SmartHomeScenarioUi("zigbee_knob_control", "Кнопка / крутилка Zigbee", "Нажатие / поворот", "Громкость, пауза, «Моя волна»", "offline", false),
                SmartHomeScenarioUi("ha_evening_scene", "Вечерняя сцена HA", "По времени 21:00", "Включить сцену HA + тихий режим", "online", false)
            )
        )
    }

    val deviceItems = remember(
        dedupedSpeakers,
        showActiveVirtual,
        connectedMac,
        connectingMac,
        isConnecting,
        activeSpeakerName,
        cleanActiveRoom,
        activeSpeakerVolume,
        activeSpeakerPlaying,
        rememberedRooms
    ) {
        when {
            showActiveVirtual -> {
                val statusText = if (activeSpeakerPlaying) {
                    "Играет • $activeSpeakerVolume%"
                } else {
                    "В сети • $activeSpeakerVolume%"
                }
                listOf(
                    HomeDeviceItem(
                        key = "active_virtual",
                        slot = HomeDeviceSlot.ActiveVirtual,
                        title = activeSpeakerName.ifBlank { "AtriStation" },
                        room = cleanActiveRoom.ifBlank { UNASSIGNED_ROOM },
                        isOnline = true,
                        isConnectingThis = false,
                        statusText = statusText
                    )
                )
            }

            dedupedSpeakers.isEmpty() -> emptyList()

            else -> dedupedSpeakers.mapIndexed { idx, speaker ->
                val isOnline = connectedMac != null && (
                    speaker.mac.equals(connectedMac, ignoreCase = true) ||
                        (connectedMac == "__active__" && idx == 0)
                    )
                val isConnectingThis = !isOnline && isConnecting &&
                    connectingMac != null &&
                    speaker.mac.equals(connectingMac, ignoreCase = true)
                val statusText = when {
                    isOnline && activeSpeakerPlaying -> "Играет • $activeSpeakerVolume%"
                    isOnline -> "В сети • $activeSpeakerVolume%"
                    isConnectingThis -> "Подключение…"
                    else -> "Не в сети"
                }
                val roomKey = speaker.mac.trim().uppercase()
                val rememberedRoom = rememberedRooms[roomKey].orEmpty()
                val room = when {
                    isOnline && cleanActiveRoom.isNotBlank() -> cleanActiveRoom
                    rememberedRoom.isNotBlank() -> rememberedRoom
                    else -> UNASSIGNED_ROOM
                }
                HomeDeviceItem(
                    key = "saved_${speaker.mac.trim().uppercase()}",
                    slot = HomeDeviceSlot.Saved(speaker),
                    title = speaker.name.ifBlank { "AtriStation" },
                    room = room,
                    isOnline = isOnline,
                    isConnectingThis = isConnectingThis,
                    statusText = statusText
                )
            }
        }
    }

    val roomSections = remember(deviceItems) {
        deviceItems
            .groupBy { it.room }
            .entries
            .sortedWith(
                compareBy<Map.Entry<String, List<HomeDeviceItem>>> { it.key != UNASSIGNED_ROOM }
                    .thenBy { it.key.lowercase() }
            )
            .map { (roomName, items) ->
                HomeRoomSection(
                    roomName = roomName,
                    rows = items.chunked(2)
                )
            }
    }

    val totalCount = deviceItems.size
    val onlineCount = remember(deviceItems) { deviceItems.count { it.isOnline } }
    val offlineCount = (totalCount - onlineCount).coerceAtLeast(0)
    val namedRoomCount = remember(roomSections) {
        roomSections.count { it.roomName != UNASSIGNED_ROOM }
    }

    val heroSubtitle = when {
        connectedMac != null && activeSpeakerPlaying && activeSpeakerTrack.isNotBlank() ->
            "Играет · $activeSpeakerTrack"
        connectedMac != null ->
            activeSpeakerName.ifBlank { "AtriStation" }
        isConnecting ->
            "Поиск колонки…"
        totalCount > 0 ->
            "Умный дом · $totalCount ${pluralizeDevice(totalCount)}"
        else ->
            "Умная акустика"
    }

    BoxWithConstraints(
        modifier = modifier
            .fillMaxSize()
            .background(TypeUI.SurfaceBackdrop)
    ) {
        val minSheetHeight = (maxHeight - 138.dp).coerceAtLeast(360.dp)

        // Looping muted video hero backdrop behind "AtriStation"
        HomeHeroVideoBackdrop(
            palette = palette,
            modifier = Modifier
                .fillMaxWidth()
                .height(260.dp)
        )

        Column(
            modifier = Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
        ) {
            // Compact AtriOS Speaker Hero Strip
            HomeHeroStrip(
                palette = palette,
                subtitle = heroSubtitle,
                isOnline = connectedMac != null,
                isPlaying = connectedMac != null && activeSpeakerPlaying,
                onClick = if (connectedMac != null) onOpenActiveSpeaker else null
            )

            // Rounded 24.dp top-corner dark sheet
            Surface(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = minSheetHeight),
                shape = RoundedCornerShape(
                    topStart = TypeUI.RadiusSheet,
                    topEnd = TypeUI.RadiusSheet
                ),
                color = palette.surfaceBg
            ) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(
                            start = 16.dp,
                            end = 16.dp,
                            top = 20.dp,
                            bottom = 112.dp
                        ),
                    verticalArrangement = Arrangement.spacedBy(18.dp)
                ) {
                    // Sheet Header: "Мой дом" + single "+" circular button
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween
                    ) {
                        Text(
                            text = "Мой дом",
                            color = TypeUI.TextPrimary,
                            fontSize = 26.sp,
                            fontWeight = FontWeight.Bold,
                            letterSpacing = (-0.4).sp,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f)
                        )
                        HomeHeaderIconButton(
                            icon = Icons.Rounded.Add,
                            contentDescription = "Добавить",
                            palette = palette,
                            onClick = { showPlusMenu = true }
                        )
                    }

                    // Compact horizontal live status pills
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(10.dp)
                    ) {
                        when {
                            onlineCount > 0 -> {
                                HomeStatusChip(
                                    icon = Icons.Rounded.Wifi,
                                    iconTint = TypeUI.Success,
                                    title = "В сети • $onlineCount",
                                    subtitle = if (activeSpeakerPlaying) "Играет" else "${onlineCount} ${pluralizeDevice(onlineCount)}",
                                    palette = palette
                                )
                            }

                            isConnecting -> {
                                HomeStatusChip(
                                    icon = null,
                                    iconTint = palette.accent,
                                    title = "Подключение…",
                                    subtitle = "Поиск колонки",
                                    palette = palette,
                                    showSpinner = true
                                )
                            }

                            else -> {
                                HomeStatusChip(
                                    icon = Icons.Rounded.WifiOff,
                                    iconTint = TypeUI.Destructive,
                                    title = "Не в сети • $offlineCount",
                                    subtitle = if (totalCount == 0) "Нет устройств" else "$offlineCount ${pluralizeDevice(offlineCount)}",
                                    palette = palette
                                )
                            }
                        }

                        HomeStatusChip(
                            icon = Icons.Rounded.Speaker,
                            iconTint = palette.accent,
                            title = "Колонки • $totalCount",
                            subtitle = if (namedRoomCount > 0) {
                                "$namedRoomCount комн."
                            } else {
                                "AtriOS"
                            },
                            palette = palette
                        )
                    }

                    // Room-grouped device sections or empty state
                    if (deviceItems.isEmpty()) {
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
                    } else {
                        roomSections.forEach { section ->
                            Column(
                                modifier = Modifier.fillMaxWidth(),
                                verticalArrangement = Arrangement.spacedBy(12.dp)
                            ) {
                                Text(
                                    text = section.roomName,
                                    color = TypeUI.TextPrimary,
                                    fontSize = 18.sp,
                                    fontWeight = FontWeight.Bold,
                                    letterSpacing = (-0.2).sp,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )

                                section.rows.forEach { row ->
                                    Row(
                                        modifier = Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.spacedBy(12.dp)
                                    ) {
                                        row.forEach { item ->
                                            HomeSpeakerCard(
                                                title = item.title,
                                                statusText = item.statusText,
                                                isOnline = item.isOnline,
                                                isConnectingThis = item.isConnectingThis,
                                                palette = palette,
                                                onCardClick = {
                                                    when (val slot = item.slot) {
                                                        is HomeDeviceSlot.Saved -> onOpenSpeaker(slot.speaker)
                                                        HomeDeviceSlot.ActiveVirtual -> onOpenActiveSpeaker()
                                                    }
                                                },
                                                onActionClick = {
                                                    when (val slot = item.slot) {
                                                        is HomeDeviceSlot.Saved -> onToggleConnectSpeaker(slot.speaker)
                                                        HomeDeviceSlot.ActiveVirtual -> onOpenActiveSpeaker()
                                                    }
                                                },
                                                modifier = Modifier.weight(1f)
                                            )
                                        }
                                        if (row.size == 1) {
                                            Spacer(modifier = Modifier.weight(1f))
                                        }
                                    }
                                }
                            }
                        }
                    }

                }
            }
        }
    }

    if (showPlusMenu) {
        ModalBottomSheet(
            onDismissRequest = { showPlusMenu = false },
            containerColor = palette.surfaceBg
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 10.dp)
                    .navigationBarsPadding(),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                Text(
                    text = "Добавить",
                    color = TypeUI.TextPrimary,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.Bold
                )
                AtriSurfaceCard(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable {
                            showPlusMenu = false
                            onOpenAddSpeaker()
                        },
                    shape = RoundedCornerShape(TypeUI.RadiusCard),
                    containerColor = palette.cardBg,
                    contentPadding = PaddingValues(14.dp)
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp)
                    ) {
                        AtriIconBadge(
                            icon = Icons.Rounded.Speaker,
                            tint = palette.accent,
                            containerColor = palette.accent.copy(alpha = 0.14f),
                            size = 38.dp,
                            iconSize = 19.dp
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            Text("Добавить колонку", color = TypeUI.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                            Text("Поиск и подключение AtriStation", color = TypeUI.TextSecondary, fontSize = 12.sp)
                        }
                    }
                }
                AtriSurfaceCard(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable(enabled = hasZigbeeSpeakerOnline) {
                            showPlusMenu = false
                            showZigbeeSheet = true
                        },
                    shape = RoundedCornerShape(TypeUI.RadiusCard),
                    containerColor = palette.cardBg,
                    contentPadding = PaddingValues(14.dp)
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp)
                    ) {
                        AtriIconBadge(
                            icon = Icons.Rounded.Router,
                            tint = if (hasZigbeeSpeakerOnline) TypeUI.Success else TypeUI.TextSecondary,
                            containerColor = (if (hasZigbeeSpeakerOnline) TypeUI.Success else TypeUI.TextSecondary).copy(alpha = 0.14f),
                            size = 38.dp,
                            iconSize = 19.dp
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                "Добавить устройство Zigbee",
                                color = if (hasZigbeeSpeakerOnline) TypeUI.TextPrimary else TypeUI.TextSecondary,
                                fontSize = 15.sp,
                                fontWeight = FontWeight.SemiBold
                            )
                            Text(
                                if (hasZigbeeSpeakerOnline) "Датчики, лампы, кнопки и сценарии"
                                else "Нужна колонка с Zigbee в сети",
                                color = TypeUI.TextSecondary,
                                fontSize = 12.sp
                            )
                        }
                    }
                }
                Spacer(Modifier.height(10.dp))
            }
        }
    }

    if (showZigbeeSheet) {
        ModalBottomSheet(
            onDismissRequest = { showZigbeeSheet = false },
            containerColor = palette.surfaceBg
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 8.dp)
                    .navigationBarsPadding(),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                Text(
                    text = "Умный дом и устройства Zigbee",
                    color = TypeUI.TextPrimary,
                    fontSize = 18.sp,
                    fontWeight = FontWeight.Bold
                )
                SmartHomeSection(
                    scenarios = smartHomeScenarios,
                    onToggleScenario = { id, enabled ->
                        smartHomeScenarios = smartHomeScenarios.map {
                            if (it.id == id) it.copy(enabled = enabled) else it
                        }
                    },
                    onAddScenario = { newSc ->
                        smartHomeScenarios = smartHomeScenarios + newSc
                    },
                    onDeleteScenario = { id ->
                        smartHomeScenarios = smartHomeScenarios.filterNot { it.id == id }
                    }
                )
                Spacer(Modifier.height(16.dp))
            }
        }
    }
}

@Composable
private fun HomeHeroStrip(
    palette: AppPalette,
    subtitle: String,
    isOnline: Boolean,
    isPlaying: Boolean,
    onClick: (() -> Unit)?
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .statusBarsPadding()
            .let { if (onClick != null) it.clickable(onClick = onClick) else it }
            .padding(horizontal = 20.dp, vertical = 18.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        // Sculpted AtriOS speaker silhouette badge with subtle accent ring
        Box(
            modifier = Modifier
                .size(58.dp)
                .clip(RoundedCornerShape(18.dp))
                .background(
                    Brush.verticalGradient(
                        colors = listOf(
                            palette.cardHighBg,
                            palette.cardBg
                        )
                    )
                ),
            contentAlignment = Alignment.Center
        ) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(
                        Brush.radialGradient(
                            colors = listOf(
                                palette.accent.copy(alpha = if (isOnline) 0.28f else 0.14f),
                                Color.Transparent
                            )
                        )
                    )
            )
            // Top LED ring accent mimicking a smart speaker
            Box(
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .padding(top = 7.dp)
                    .width(24.dp)
                    .height(3.dp)
                    .clip(RoundedCornerShape(TypeUI.RadiusPill))
                    .background(
                        if (isOnline) palette.accent else TypeUI.TextSecondary.copy(alpha = 0.45f)
                    )
            )
            Icon(
                imageVector = if (isPlaying) Icons.Rounded.GraphicEq else Icons.Rounded.Speaker,
                contentDescription = null,
                tint = if (isOnline) TypeUI.TextPrimary else TypeUI.TextSecondary,
                modifier = Modifier
                    .padding(top = 6.dp)
                    .size(26.dp)
            )
        }

        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(3.dp)
        ) {
            Text(
                text = "AtriOS",
                color = TypeUI.TextPrimary,
                fontSize = 20.sp,
                fontWeight = FontWeight.Bold,
                letterSpacing = (-0.3).sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                if (isOnline) {
                    Box(
                        modifier = Modifier
                            .size(7.dp)
                            .clip(CircleShape)
                            .background(TypeUI.Success)
                    )
                }
                Text(
                    text = subtitle,
                    color = if (isOnline) TypeUI.TextPrimary.copy(alpha = 0.85f) else TypeUI.TextSecondary,
                    fontSize = 13.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}

@Composable
private fun HomeStatusChip(
    icon: ImageVector?,
    iconTint: Color,
    title: String,
    subtitle: String,
    palette: AppPalette,
    showSpinner: Boolean = false
) {
    Surface(
        shape = RoundedCornerShape(16.dp),
        color = palette.cardBg,
        border = BorderStroke(1.dp, TypeUI.Hairline)
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 13.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            if (showSpinner) {
                CircularProgressIndicator(
                    modifier = Modifier.size(18.dp),
                    strokeWidth = 2.dp,
                    color = iconTint
                )
            } else if (icon != null) {
                Icon(
                    imageVector = icon,
                    contentDescription = null,
                    tint = iconTint,
                    modifier = Modifier.size(19.dp)
                )
            }
            Column(verticalArrangement = Arrangement.spacedBy(1.dp)) {
                Text(
                    text = title,
                    color = TypeUI.TextPrimary,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                Text(
                    text = subtitle,
                    color = TypeUI.TextSecondary,
                    fontSize = 11.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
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
        modifier = Modifier.size(48.dp),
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
    val interactionSource = remember { androidx.compose.foundation.interaction.MutableInteractionSource() }
    Surface(
        onClick = onCardClick,
        interactionSource = interactionSource,
        modifier = modifier
            .heightIn(min = 148.dp)
            .animatePressScale(interactionSource, pressedScale = 0.985f),
        shape = RoundedCornerShape(TypeUI.RadiusCard),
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
                    size = 40.dp,
                    iconSize = 21.dp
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
                                    modifier = Modifier.size(15.dp),
                                    strokeWidth = 2.dp,
                                    color = palette.accent
                                )
                            }
                        }
                    }

                    isOnline -> {
                        Surface(
                            onClick = onActionClick,
                            modifier = Modifier.size(48.dp),
                            shape = CircleShape,
                            color = TypeUI.Success.copy(alpha = 0.16f)
                        ) {
                            Box(
                                modifier = Modifier.fillMaxSize(),
                                contentAlignment = Alignment.Center
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.PowerSettingsNew,
                                    contentDescription = "Отключить колонку",
                                    tint = TypeUI.Success,
                                    modifier = Modifier.size(18.dp)
                                )
                            }
                        }
                    }

                    else -> {
                        Surface(
                            onClick = onActionClick,
                            modifier = Modifier.size(48.dp),
                            shape = CircleShape,
                            color = TypeUI.Destructive.copy(alpha = 0.12f)
                        ) {
                            Box(
                                modifier = Modifier.fillMaxSize(),
                                contentAlignment = Alignment.Center
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.WifiOff,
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
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    if (isOnline) {
                        Box(
                            modifier = Modifier
                                .size(7.dp)
                                .clip(CircleShape)
                                .background(TypeUI.Success)
                        )
                    }
                    Text(
                        text = statusText,
                        color = when {
                            isOnline -> TypeUI.TextPrimary.copy(alpha = 0.88f)
                            isConnectingThis -> palette.accent
                            else -> TypeUI.TextSecondary
                        },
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

private fun pluralizeDevice(count: Int): String {
    val hundreds = count % 100
    val units = count % 10
    return when {
        hundreds in 11..14 -> "устройств"
        units == 1 -> "устройство"
        units in 2..4 -> "устройства"
        else -> "устройств"
    }
}

@Composable
private fun HomeHeroVideoBackdrop(
    palette: AppPalette,
    modifier: Modifier = Modifier
) {
    val reducedMotion = rememberReducedMotion()
    val mediaPlayerRef = remember { mutableStateOf<MediaPlayer?>(null) }
    val surfaceRef = remember { mutableStateOf<android.view.Surface?>(null) }

    fun releasePlayer() {
        try {
            mediaPlayerRef.value?.apply {
                try {
                    if (isPlaying) stop()
                } catch (_: Exception) {}
                release()
            }
        } catch (_: Exception) {}
        mediaPlayerRef.value = null
        try {
            surfaceRef.value?.release()
        } catch (_: Exception) {}
        surfaceRef.value = null
    }

    DisposableEffect(Unit) {
        onDispose { releasePlayer() }
    }

    LaunchedEffect(reducedMotion) {
        if (reducedMotion) releasePlayer()
    }

    Box(modifier = modifier) {
        // Fallback gradient shown before the first video frame or on headless emulators
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(
                    Brush.verticalGradient(
                        colors = listOf(
                            palette.aura1.copy(alpha = 0.24f),
                            palette.aura2.copy(alpha = 0.09f),
                            palette.surfaceBg
                        )
                    )
                )
        )

        if (!reducedMotion) {
        AndroidView(
            factory = { ctx ->
                TextureView(ctx).apply {
                    isOpaque = false
                    surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                        override fun onSurfaceTextureAvailable(
                            st: SurfaceTexture,
                            width: Int,
                            height: Int
                        ) {
                            releasePlayer()
                            try {
                                val androidSurface = android.view.Surface(st)
                                surfaceRef.value = androidSurface
                                val uri = Uri.parse("android.resource://${ctx.packageName}/${R.raw.home_hero_bg}")
                                val mp = MediaPlayer().apply {
                                    setDataSource(ctx, uri)
                                    setSurface(androidSurface)
                                    isLooping = true
                                    setVolume(0f, 0f)
                                    setVideoScalingMode(MediaPlayer.VIDEO_SCALING_MODE_SCALE_TO_FIT_WITH_CROPPING)
                                    setOnPreparedListener { player ->
                                        try {
                                            player.isLooping = true
                                            player.setVolume(0f, 0f)
                                            player.start()
                                        } catch (_: Exception) {}
                                    }
                                    setOnErrorListener { _, _, _ -> true }
                                    prepareAsync()
                                }
                                mediaPlayerRef.value = mp
                            } catch (_: Exception) {
                                releasePlayer()
                            }
                        }

                        override fun onSurfaceTextureSizeChanged(
                            st: SurfaceTexture,
                            width: Int,
                            height: Int
                        ) = Unit

                        override fun onSurfaceTextureDestroyed(st: SurfaceTexture): Boolean {
                            releasePlayer()
                            return true
                        }

                        override fun onSurfaceTextureUpdated(st: SurfaceTexture) = Unit
                    }
                }
            },
            modifier = Modifier.fillMaxSize()
        )

        }

        // Smooth dark vertical scrim so hero text stays crisp and blends into the sheet below
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(
                    Brush.verticalGradient(
                        colors = listOf(
                            Color(0x55000000),
                            Color(0x9913141A),
                            palette.surfaceBg
                        )
                    )
                )
        )
    }
}
