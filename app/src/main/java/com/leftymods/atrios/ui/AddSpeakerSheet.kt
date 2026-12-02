package com.leftymods.atrios.ui

import android.bluetooth.BluetoothDevice
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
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
import androidx.compose.material.icons.rounded.Bluetooth
import androidx.compose.material.icons.rounded.Cloud
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.leftymods.atrios.data.RelayConfig
import com.leftymods.atrios.model.SavedSpeaker
import com.leftymods.atrios.ui.theme.AppPalette
import com.leftymods.atrios.ui.theme.TypeUI

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddSpeakerSheet(
    palette: AppPalette,
    hasBtPermissions: Boolean,
    savedSpeakers: List<SavedSpeaker>,
    bondedDevices: List<BluetoothDevice>,
    relayConfig: RelayConfig,
    isConnecting: Boolean,
    connStatusText: String,
    onRequestBtPermissions: () -> Unit,
    onRefreshBonded: () -> Unit,
    onConnectDevice: (BluetoothDevice) -> Unit,
    onForgetSpeaker: (String) -> Unit,
    onConnectRelay: (RelayConfig) -> Unit,
    onDismiss: () -> Unit
) {
    var relayExpanded by rememberSaveable {
        mutableStateOf(relayConfig.deviceId.isNotBlank() || relayConfig.token.isNotBlank())
    }
    var gatewayUrl by remember(relayConfig.gatewayUrl) { mutableStateOf(relayConfig.gatewayUrl) }
    var deviceId by remember(relayConfig.deviceId) { mutableStateOf(relayConfig.deviceId) }
    var token by remember(relayConfig.token) { mutableStateOf(relayConfig.token) }
    var tokenVisible by remember { mutableStateOf(false) }

    val textFieldColors = OutlinedTextFieldDefaults.colors(
        focusedBorderColor = palette.accent,
        unfocusedBorderColor = TypeUI.Hairline,
        focusedLabelColor = palette.accent,
        unfocusedLabelColor = TypeUI.TextSecondary,
        focusedTextColor = TypeUI.TextPrimary,
        unfocusedTextColor = TypeUI.TextPrimary,
        cursorColor = palette.accent,
        focusedContainerColor = palette.cardHighBg,
        unfocusedContainerColor = palette.cardHighBg
    )

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        containerColor = palette.surfaceBg,
        shape = RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp)
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp, vertical = 8.dp)
                .navigationBarsPadding(),
            verticalArrangement = Arrangement.spacedBy(14.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.Top,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                AtriSectionTitle(
                    text = "Добавить колонку",
                    subtitle = "Выберите устройство по Bluetooth или подключитесь через интернет",
                    modifier = Modifier.weight(1f)
                )
                Surface(
                    onClick = onRefreshBonded,
                    modifier = Modifier.size(38.dp),
                    shape = CircleShape,
                    color = palette.cardBg,
                    border = BorderStroke(1.dp, TypeUI.Hairline)
                ) {
                    Box(
                        modifier = Modifier.fillMaxSize(),
                        contentAlignment = Alignment.Center
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.Refresh,
                            contentDescription = "Обновить устройства",
                            tint = TypeUI.TextPrimary,
                            modifier = Modifier.size(19.dp)
                        )
                    }
                }
            }

            if (isConnecting) {
                AtriSurfaceCard(
                    containerColor = palette.cardHighBg,
                    contentPadding = PaddingValues(horizontal = 14.dp, vertical = 12.dp)
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp)
                    ) {
                        CircularProgressIndicator(
                            modifier = Modifier.size(18.dp),
                            strokeWidth = 2.dp,
                            color = palette.accent
                        )
                        Text(
                            text = connStatusText.ifBlank { "Подключение..." },
                            color = TypeUI.TextPrimary,
                            fontSize = 14.sp,
                            fontWeight = FontWeight.Medium
                        )
                    }
                }
            }

            if (!hasBtPermissions) {
                AtriSurfaceCard(
                    containerColor = palette.cardBg,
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
                                tint = palette.accent,
                                size = 40.dp,
                                iconSize = 20.dp
                            )
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = "Доступ к Bluetooth",
                                    color = TypeUI.TextPrimary,
                                    fontSize = 16.sp,
                                    fontWeight = FontWeight.SemiBold
                                )
                                Spacer(modifier = Modifier.height(2.dp))
                                Text(
                                    text = "Разрешите доступ к ближайшим устройствам, чтобы находить и подключать сопряжённые колонки.",
                                    color = TypeUI.TextSecondary,
                                    fontSize = 13.sp,
                                    lineHeight = 18.sp
                                )
                            }
                        }
                        AtriPillButton(
                            text = "Разрешить",
                            accentColor = palette.accent,
                            onClick = onRequestBtPermissions
                        )
                    }
                }
            } else {
                DevicePickerSection(
                    savedSpeakers = savedSpeakers,
                    bondedDevices = bondedDevices,
                    onConnect = { device ->
                        onConnectDevice(device)
                        onDismiss()
                    },
                    onForgetSaved = onForgetSpeaker
                )
            }

            AtriSurfaceCard(
                containerColor = palette.cardBg,
                contentPadding = PaddingValues(16.dp)
            ) {
                Column(
                    modifier = Modifier.fillMaxWidth(),
                    verticalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .clickable { relayExpanded = !relayExpanded },
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp)
                    ) {
                        AtriIconBadge(
                            icon = Icons.Rounded.Cloud,
                            tint = palette.accent,
                            size = 38.dp,
                            iconSize = 20.dp
                        )
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = "Подключение через интернет (Relay)",
                                color = TypeUI.TextPrimary,
                                fontSize = 15.sp,
                                fontWeight = FontWeight.SemiBold
                            )
                            Text(
                                text = "Управление колонкой вне зоны Bluetooth",
                                color = TypeUI.TextSecondary,
                                fontSize = 12.sp
                            )
                        }
                        Icon(
                            imageVector = if (relayExpanded) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                            contentDescription = if (relayExpanded) "Свернуть" else "Развернуть",
                            tint = TypeUI.TextSecondary,
                            modifier = Modifier.size(22.dp)
                        )
                    }

                    AnimatedVisibility(visible = relayExpanded) {
                        Column(
                            modifier = Modifier.fillMaxWidth(),
                            verticalArrangement = Arrangement.spacedBy(10.dp)
                        ) {
                            OutlinedTextField(
                                value = gatewayUrl,
                                onValueChange = { gatewayUrl = it },
                                label = { Text("URL шлюза") },
                                placeholder = { Text("https://ai.leftymods.tech") },
                                singleLine = true,
                                shape = RoundedCornerShape(14.dp),
                                colors = textFieldColors,
                                modifier = Modifier.fillMaxWidth()
                            )
                            OutlinedTextField(
                                value = deviceId,
                                onValueChange = { deviceId = it },
                                label = { Text("Device ID") },
                                singleLine = true,
                                shape = RoundedCornerShape(14.dp),
                                colors = textFieldColors,
                                modifier = Modifier.fillMaxWidth()
                            )
                            OutlinedTextField(
                                value = token,
                                onValueChange = { token = it },
                                label = { Text("Токен") },
                                singleLine = true,
                                shape = RoundedCornerShape(14.dp),
                                colors = textFieldColors,
                                visualTransformation = if (tokenVisible) VisualTransformation.None else PasswordVisualTransformation(),
                                trailingIcon = {
                                    IconButton(onClick = { tokenVisible = !tokenVisible }) {
                                        Icon(
                                            imageVector = if (tokenVisible) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                                            contentDescription = if (tokenVisible) "Скрыть токен" else "Показать токен",
                                            tint = TypeUI.TextSecondary
                                        )
                                    }
                                },
                                modifier = Modifier.fillMaxWidth()
                            )
                            val canConnectRelay = gatewayUrl.trim().isNotEmpty() &&
                                deviceId.trim().isNotEmpty() &&
                                token.trim().isNotEmpty()
                            Button(
                                onClick = {
                                    val cfg = RelayConfig(
                                        gatewayUrl = gatewayUrl.trim(),
                                        deviceId = deviceId.trim(),
                                        token = token.trim()
                                    )
                                    onConnectRelay(cfg)
                                    onDismiss()
                                },
                                enabled = canConnectRelay,
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .height(46.dp),
                                shape = RoundedCornerShape(14.dp),
                                colors = ButtonDefaults.buttonColors(
                                    containerColor = palette.accent,
                                    contentColor = palette.onAccent,
                                    disabledContainerColor = palette.accent.copy(alpha = 0.25f),
                                    disabledContentColor = TypeUI.TextSecondary
                                )
                            ) {
                                Text(
                                    text = "Подключиться",
                                    fontSize = 15.sp,
                                    fontWeight = FontWeight.SemiBold
                                )
                            }
                        }
                    }
                }
            }

            Spacer(modifier = Modifier.height(12.dp))
        }
    }
}
