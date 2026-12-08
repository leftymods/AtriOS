package com.leftymods.atrios.ui

import android.annotation.SuppressLint
import android.bluetooth.BluetoothDevice
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.leftymods.atrios.model.SavedSpeaker
import com.leftymods.atrios.ui.theme.TypeUI

@SuppressLint("MissingPermission")
@Composable
fun DevicePickerSection(
    savedSpeakers: List<SavedSpeaker>,
    bondedDevices: List<BluetoothDevice>,
    onConnect: (BluetoothDevice) -> Unit,
    onForgetSaved: (String) -> Unit
) {
    var confirmRemoveSavedMac by remember { mutableStateOf<String?>(null) }
    val uniqueSaved = savedSpeakers.distinctBy { it.mac.trim().uppercase() }
    val savedMacs = uniqueSaved.map { it.mac.trim().uppercase() }.toSet()
    val uniqueBonded = bondedDevices.distinctBy { it.address.trim().uppercase() }
    val bondedByMac = uniqueBonded.associateBy { it.address.trim().uppercase() }
    val otherBondedDevices = uniqueBonded.filterNot { it.address.trim().uppercase() in savedMacs }
    val accent = MaterialTheme.colorScheme.primary

    if (uniqueSaved.isNotEmpty()) {
        AtriSurfaceCard(
            shape = RoundedCornerShape(TypeUI.RadiusCard),
            containerColor = MaterialTheme.colorScheme.surfaceVariant,
            contentPadding = PaddingValues(16.dp)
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
                        icon = Icons.Rounded.DevicesOther,
                        tint = accent,
                        size = 38.dp,
                        iconSize = 20.dp
                    )
                    Text(
                        text = "Сохранённые колонки AtriOS",
                        color = TypeUI.TextPrimary,
                        fontSize = 16.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                }
                uniqueSaved.forEach { saved ->
                    val bonded = bondedByMac[saved.mac.trim().uppercase()]
                    Surface(
                        shape = RoundedCornerShape(16.dp),
                        color = MaterialTheme.colorScheme.surfaceContainerHigh,
                        border = BorderStroke(1.dp, TypeUI.Hairline)
                    ) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 12.dp, vertical = 10.dp),
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Box(
                                modifier = Modifier
                                    .size(8.dp)
                                    .clip(CircleShape)
                                    .background(if (bonded != null) TypeUI.Success else TypeUI.TextSecondary.copy(alpha = 0.45f))
                            )
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = saved.model.ifBlank { saved.name },
                                    color = TypeUI.TextPrimary,
                                    fontSize = 15.sp,
                                    fontWeight = FontWeight.SemiBold,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                                val meta = buildList {
                                    if (saved.codename.isNotBlank()) add(saved.codename)
                                    if (saved.fwVersion.isNotBlank()) add("v${saved.fwVersion}")
                                    add(saved.mac)
                                }.joinToString(" · ")
                                Text(
                                    text = meta,
                                    color = TypeUI.TextSecondary,
                                    fontSize = 12.sp,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                            }
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(4.dp)
                            ) {
                                if (bonded != null) {
                                    AtriPillButton(
                                        text = "Подкл.",
                                        accentColor = accent,
                                        onClick = { onConnect(bonded) }
                                    )
                                } else {
                                    Text(
                                        text = "Нет пары",
                                        color = TypeUI.Destructive,
                                        fontSize = 12.sp,
                                        fontWeight = FontWeight.Medium
                                    )
                                }
                                IconButton(
                                    onClick = { confirmRemoveSavedMac = saved.mac },
                                    modifier = Modifier.size(48.dp)
                                ) {
                                    Icon(
                                        imageVector = Icons.Rounded.DeleteOutline,
                                        contentDescription = "Забыть",
                                        tint = TypeUI.TextSecondary,
                                        modifier = Modifier.size(19.dp)
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if (otherBondedDevices.isNotEmpty() || uniqueSaved.isEmpty()) {
        AtriSurfaceCard(
            shape = RoundedCornerShape(TypeUI.RadiusCard),
            containerColor = MaterialTheme.colorScheme.surfaceVariant,
            contentPadding = PaddingValues(16.dp)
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
                        icon = Icons.Rounded.Bluetooth,
                        tint = accent,
                        size = 38.dp,
                        iconSize = 20.dp
                    )
                    Text(
                        text = "Сопряжённые Bluetooth-устройства",
                        color = TypeUI.TextPrimary,
                        fontSize = 16.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                }
                if (otherBondedDevices.isEmpty()) {
                    Text(
                        text = "Нет сопряжённых колонок. Сначала выполните сопряжение в настройках Bluetooth телефона.",
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp,
                        lineHeight = 18.sp
                    )
                } else {
                    otherBondedDevices.forEach { dev ->
                        Surface(
                            onClick = { onConnect(dev) },
                            shape = RoundedCornerShape(16.dp),
                            color = MaterialTheme.colorScheme.surfaceContainerHigh,
                            border = BorderStroke(1.dp, TypeUI.Hairline)
                        ) {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(horizontal = 12.dp, vertical = 10.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(12.dp)
                            ) {
                                AtriIconBadge(
                                    icon = Icons.Rounded.Speaker,
                                    tint = accent,
                                    size = 36.dp,
                                    iconSize = 18.dp
                                )
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(
                                        text = dev.name ?: "AtriOS Speaker",
                                        color = TypeUI.TextPrimary,
                                        fontSize = 15.sp,
                                        fontWeight = FontWeight.Medium,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                    Text(
                                        text = dev.address,
                                        color = TypeUI.TextSecondary,
                                        fontSize = 12.sp
                                    )
                                }
                                Icon(
                                    imageVector = Icons.Rounded.ChevronRight,
                                    contentDescription = null,
                                    tint = TypeUI.TextChevron,
                                    modifier = Modifier.size(20.dp)
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    val pendingRemoveSavedMac = confirmRemoveSavedMac
    if (pendingRemoveSavedMac != null) {
        ConfirmDestructiveDialog(
            title = "Удалить колонку?",
            message = "Колонка будет удалена из списка. Подключить её можно будет заново.",
            confirmText = "Удалить",
            onConfirm = {
                onForgetSaved(pendingRemoveSavedMac)
                confirmRemoveSavedMac = null
            },
            onDismiss = { confirmRemoveSavedMac = null }
        )
    }
}
