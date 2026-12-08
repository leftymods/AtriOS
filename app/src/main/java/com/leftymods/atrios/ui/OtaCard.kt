package com.leftymods.atrios.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.leftymods.atrios.AppReleaseInfo
import com.leftymods.atrios.model.OtaStatus
import com.leftymods.atrios.ui.theme.AppPalette
import com.leftymods.atrios.ui.theme.TypeUI
import java.util.Locale

@Composable
fun FirmwareOtaCard(
    fwVersion: String,
    ota: OtaStatus,
    palette: AppPalette,
    onCheckOta: () -> Unit,
    onRefreshOtaStatus: () -> Unit,
    onApplyOta: (Boolean) -> Unit,
    onRollbackOta: (Boolean) -> Unit,
    onRebootNow: () -> Unit
) {
    var showApplyDialog by remember { mutableStateOf(false) }
    var showRollbackDialog by remember { mutableStateOf(false) }
    var autoReboot by remember { mutableStateOf(true) }
    var showChangelog by remember { mutableStateOf(false) }
    var localCheckingOta by remember { mutableStateOf(false) }

    val reducedMotion = rememberReducedMotion()
    val animatedOtaProgress by animateFloatAsState(
        targetValue = (ota.progress / 100f).coerceIn(0f, 1f),
        animationSpec = if (reducedMotion) snap() else tween(320, easing = FastOutSlowInEasing),
        label = "otaProgress"
    )

    LaunchedEffect(ota.state, ota.updateAvailable, ota.lastCheckTs) {
        if (ota.state != "checking" && (ota.updateAvailable || ota.state in setOf("up_to_date", "available", "error", "installed", "rolled_back"))) {
            localCheckingOta = false
        }
    }

    val isCheckingOtaNow = localCheckingOta || ota.state == "checking"
    LaunchedEffect(ota.state, localCheckingOta) {
        if (isCheckingOtaNow && !ota.updateAvailable) {
            repeat(6) {
                kotlinx.coroutines.delay(2500L)
                if (ota.updateAvailable || (ota.state != "checking" && !localCheckingOta)) return@LaunchedEffect
                onRefreshOtaStatus()
            }
            localCheckingOta = false
        } else if (ota.isBusy && ota.state != "checking") {
            repeat(60) {
                kotlinx.coroutines.delay(2500L)
                if (!ota.isBusy) return@LaunchedEffect
                onRefreshOtaStatus()
            }
        }
    }

    val displayFw = ota.currentVersion.ifBlank { fwVersion.ifBlank { "—" } }
    val otaStatusText = when {
        !ota.error.isNullOrBlank() -> "Ошибка: ${ota.error}"
        ota.state == "checking" || localCheckingOta -> "Проверка обновлений..."
        ota.state == "downloading" -> {
            val mb = if (ota.downloadedBytes > 0L && ota.assetSize > 0L) {
                " (${formatMb(ota.downloadedBytes)} / ${formatMb(ota.assetSize)})"
            } else ""
            "Загрузка прошивки: ${ota.progress}%$mb"
        }
        ota.state == "verifying" -> "Проверка целостности..."
        ota.state == "installing" -> "Установка прошивки: ${ota.progress}%"
        ota.state == "rolling_back" -> "Откат прошивки..."
        ota.rebootRequired -> "Обновление установлено. Требуется перезагрузка."
        ota.updateAvailable && !ota.latestVersion.isNullOrBlank() -> {
            val sz = if (ota.assetSize > 0L) " (${formatMb(ota.assetSize)})" else ""
            "Доступна новая версия v${ota.latestVersion}$sz"
        }
        ota.state == "up_to_date" || ota.state == "installed" -> "Установлена актуальная версия v$displayFw"
        ota.state == "rolled_back" -> "Выполнен откат до версии v$displayFw"
        ota.message.isNotBlank() -> ota.message
        else -> null
    }

    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = palette.cardBg,
        contentPadding = PaddingValues(18.dp)
    ) {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.SystemUpdate,
                    tint = palette.accent,
                    size = 40.dp,
                    iconSize = 20.dp
                )
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Прошивка колонки (OTA)",
                        color = TypeUI.TextPrimary,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 16.sp
                    )
                    Text(
                        text = "Текущая версия v$displayFw",
                        color = TypeUI.TextSecondary,
                        fontWeight = FontWeight.Medium,
                        fontSize = 13.sp
                    )
                }
                val (badgeText, badgeColor) = when {
                    !ota.error.isNullOrBlank() -> "Ошибка" to TypeUI.Destructive
                    ota.isBusy && ota.state != "checking" -> "${ota.progress}%" to palette.accent
                    ota.rebootRequired -> "Ребут" to TypeUI.Warning
                    ota.updateAvailable && !ota.latestVersion.isNullOrBlank() -> "v${ota.latestVersion}" to palette.accent
                    ota.state == "up_to_date" || ota.state == "installed" -> "Актуально" to TypeUI.Success
                    else -> null to TypeUI.TextSecondary
                }
                if (badgeText != null) {
                    Surface(
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        color = badgeColor.copy(alpha = 0.15f)
                    ) {
                        Text(
                            text = badgeText,
                            color = badgeColor,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.padding(horizontal = 9.dp, vertical = 3.dp)
                        )
                    }
                }
            }

            if (otaStatusText != null) {
                Text(
                    text = otaStatusText,
                    color = if (!ota.error.isNullOrBlank()) TypeUI.Destructive else TypeUI.TextSecondary,
                    fontSize = 13.sp,
                    lineHeight = 18.sp
                )
            }

            if (ota.updateAvailable && !ota.changelog.isNullOrBlank()) {
                TextButton(
                    onClick = { showChangelog = !showChangelog },
                    contentPadding = PaddingValues(horizontal = 4.dp, vertical = 0.dp)
                ) {
                    Text(
                        text = if (showChangelog) "Скрыть список изменений" else "Что нового",
                        color = palette.accent,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Medium
                    )
                }
                AnimatedVisibility(
                    visible = showChangelog,
                    enter = atriExpandIn(reducedMotion),
                    exit = atriExpandOut(reducedMotion)
                ) {
                    Text(
                        text = ota.changelog.trim(),
                        color = TypeUI.TextSecondary,
                        fontSize = 12.sp,
                        lineHeight = 17.sp
                    )
                }
            }

            when {
                ota.isBusy && ota.state != "checking" -> {
                    val barMod = Modifier
                        .fillMaxWidth()
                        .height(6.dp)
                        .clip(RoundedCornerShape(TypeUI.RadiusPill))
                    if (ota.progress <= 0 || ota.state == "verifying" || ota.state == "rolling_back") {
                        LinearProgressIndicator(
                            modifier = barMod,
                            color = palette.accent,
                            trackColor = TypeUI.SwitchTrackOff
                        )
                    } else {
                        LinearProgressIndicator(
                            progress = { animatedOtaProgress },
                            modifier = barMod,
                            color = palette.accent,
                            trackColor = TypeUI.SwitchTrackOff
                        )
                    }
                }
                ota.updateAvailable -> {
                    Button(
                        onClick = { showApplyDialog = true },
                        modifier = Modifier.fillMaxWidth().height(46.dp),
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        colors = ButtonDefaults.buttonColors(
                            containerColor = palette.accent,
                            contentColor = palette.onAccent
                        )
                    ) {
                        Icon(Icons.Rounded.Download, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Обновить до v${ota.latestVersion ?: "новой"}", fontWeight = FontWeight.SemiBold)
                    }
                }
                ota.rebootRequired -> {
                    Button(
                        onClick = onRebootNow,
                        modifier = Modifier.fillMaxWidth().height(46.dp),
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        colors = ButtonDefaults.buttonColors(
                            containerColor = palette.accent,
                            contentColor = palette.onAccent
                        )
                    ) {
                        Icon(Icons.Rounded.RestartAlt, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Перезагрузить колонку", fontWeight = FontWeight.SemiBold)
                    }
                }
                else -> {
                    FilledTonalButton(
                        enabled = !isCheckingOtaNow && !ota.isBusy,
                        modifier = Modifier.fillMaxWidth().height(46.dp),
                        onClick = {
                            if (!localCheckingOta && !ota.isBusy) {
                                localCheckingOta = true
                                onCheckOta()
                            }
                        },
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        colors = ButtonDefaults.filledTonalButtonColors(
                            containerColor = palette.accent.copy(alpha = 0.16f),
                            contentColor = palette.accent
                        )
                    ) {
                        if (isCheckingOtaNow) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(16.dp),
                                strokeWidth = 2.dp,
                                color = palette.accent
                            )
                        } else {
                            Icon(Icons.Rounded.Refresh, contentDescription = null, modifier = Modifier.size(18.dp))
                        }
                        Spacer(Modifier.width(6.dp))
                        Text("Проверить обновления колонки", fontWeight = FontWeight.SemiBold)
                    }
                }
            }

            if (ota.rollbackAvailable && !ota.isBusy) {
                OutlinedButton(
                    onClick = { showRollbackDialog = true },
                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                    border = BorderStroke(1.dp, TypeUI.Hairline)
                ) {
                    Icon(Icons.Rounded.History, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Откат на прошлую версию", color = TypeUI.TextPrimary)
                }
            }
        }
    }

    if (showApplyDialog) {
        AlertDialog(
            onDismissRequest = { showApplyDialog = false },
            containerColor = palette.surfaceBg,
            title = { Text("Установить обновление ${ota.latestVersion ?: ""}?", color = TypeUI.TextPrimary) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        "Колонка загрузит образ, проверит контрольную сумму и создаст резервную копию текущей прошивки для автоматического отката при сбое.",
                        color = TypeUI.TextSecondary
                    )
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(checked = autoReboot, onCheckedChange = { autoReboot = it })
                        Text("Перезагрузить автоматически после установки", color = TypeUI.TextPrimary)
                    }
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        showApplyDialog = false
                        onApplyOta(autoReboot)
                    },
                    shape = RoundedCornerShape(TypeUI.RadiusPill)
                ) { Text("Установить") }
            },
            dismissButton = {
                TextButton(onClick = { showApplyDialog = false }) { Text("Отмена") }
            }
        )
    }

    if (showRollbackDialog) {
        AlertDialog(
            onDismissRequest = { showRollbackDialog = false },
            containerColor = palette.surfaceBg,
            title = { Text("Откатить прошивку?", color = TypeUI.TextPrimary) },
            text = {
                Text(
                    "Будут восстановлены резервные копии предыдущей версии прошивки. После отката колонка перезагрузится.",
                    color = TypeUI.TextSecondary
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        showRollbackDialog = false
                        onRollbackOta(true)
                    },
                    shape = RoundedCornerShape(TypeUI.RadiusPill)
                ) { Text("Откатить и перезагрузить") }
            },
            dismissButton = {
                TextButton(onClick = { showRollbackDialog = false }) { Text("Отмена") }
            }
        )
    }
}

@Composable
fun AppUpdateCard(
    palette: AppPalette,
    curAppVer: String,
    appUpdateStatusMsg: String?,
    availableAppUpdate: AppReleaseInfo?,
    appUpdateProgress: Float?,
    checkingAppUpdate: Boolean,
    onCheckAppUpdate: () -> Unit,
    onDownloadAndInstallApp: (AppReleaseInfo) -> Unit
) {
    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = palette.cardBg,
        contentPadding = PaddingValues(18.dp)
    ) {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.InstallMobile,
                    tint = palette.accent,
                    size = 40.dp,
                    iconSize = 20.dp
                )
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Приложение AtriOS Control",
                        color = TypeUI.TextPrimary,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 16.sp
                    )
                    Text(
                        text = "Версия v$curAppVer",
                        color = palette.accent,
                        fontWeight = FontWeight.Medium,
                        fontSize = 13.sp
                    )
                }
            }

            if (appUpdateStatusMsg != null) {
                Text(
                    text = appUpdateStatusMsg,
                    color = TypeUI.TextSecondary,
                    fontSize = 13.sp,
                    lineHeight = 18.sp
                )
            }

            if (availableAppUpdate != null) {
                if (appUpdateProgress != null) {
                    LinearProgressIndicator(
                        progress = { appUpdateProgress.coerceIn(0f, 1f) },
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(6.dp)
                            .clip(RoundedCornerShape(TypeUI.RadiusPill)),
                        color = palette.accent,
                        trackColor = TypeUI.SwitchTrackOff
                    )
                    Text(
                        text = "Загрузка APK: ${(appUpdateProgress * 100).toInt()}%",
                        color = TypeUI.TextSecondary,
                        fontSize = 12.sp
                    )
                } else {
                    Button(
                        onClick = { onDownloadAndInstallApp(availableAppUpdate) },
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        colors = ButtonDefaults.buttonColors(
                            containerColor = palette.accent,
                            contentColor = palette.onAccent
                        )
                    ) {
                        Icon(Icons.Rounded.Download, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Обновить до v${availableAppUpdate.version}", fontWeight = FontWeight.SemiBold)
                    }
                }
            } else {
                FilledTonalButton(
                    enabled = !checkingAppUpdate,
                    onClick = onCheckAppUpdate,
                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                    colors = ButtonDefaults.filledTonalButtonColors(
                        containerColor = palette.accent.copy(alpha = 0.16f),
                        contentColor = palette.accent
                    )
                ) {
                    if (checkingAppUpdate) {
                        CircularProgressIndicator(
                            modifier = Modifier.size(16.dp),
                            strokeWidth = 2.dp,
                            color = palette.accent
                        )
                    } else {
                        Icon(Icons.Rounded.Refresh, contentDescription = null, modifier = Modifier.size(18.dp))
                    }
                    Spacer(Modifier.width(6.dp))
                    Text("Проверить обновления приложения", fontWeight = FontWeight.SemiBold)
                }
            }
        }
    }
}

@Composable
fun UnifiedUpdatesCard(
    fwVersion: String,
    ota: OtaStatus,
    palette: AppPalette,
    curAppVer: String,
    appUpdateStatusMsg: String?,
    availableAppUpdate: AppReleaseInfo?,
    appUpdateProgress: Float?,
    checkingAppUpdate: Boolean,
    onCheckOta: () -> Unit,
    onRefreshOtaStatus: () -> Unit,
    onApplyOta: (Boolean) -> Unit,
    onRollbackOta: (Boolean) -> Unit,
    onRebootNow: () -> Unit,
    onCheckAppUpdate: () -> Unit,
    onDownloadAndInstallApp: (AppReleaseInfo) -> Unit
) {
    var showApplyDialog by remember { mutableStateOf(false) }
    var showRollbackDialog by remember { mutableStateOf(false) }
    var autoReboot by remember { mutableStateOf(true) }
    var showChangelog by remember { mutableStateOf(false) }
    var localCheckingOta by remember { mutableStateOf(false) }

    // Clear localCheckingOta as soon as speaker settles into a terminal state
    LaunchedEffect(ota.state, ota.updateAvailable, ota.lastCheckTs) {
        if (ota.state != "checking" && (ota.updateAvailable || ota.state in setOf("up_to_date", "available", "error", "installed", "rolled_back"))) {
            localCheckingOta = false
        }
    }

    // Bounded polling: max 6 polls (15s) for "checking", max 60 polls (150s) for download/install.
    val isCheckingOtaNow = localCheckingOta || ota.state == "checking"
    LaunchedEffect(ota.state, localCheckingOta) {
        if (isCheckingOtaNow && !ota.updateAvailable) {
            repeat(6) {
                kotlinx.coroutines.delay(2500L)
                if (ota.updateAvailable || (ota.state != "checking" && !localCheckingOta)) return@LaunchedEffect
                onRefreshOtaStatus()
            }
            localCheckingOta = false
        } else if (ota.isBusy && ota.state != "checking") {
            repeat(60) {
                kotlinx.coroutines.delay(2500L)
                if (!ota.isBusy) return@LaunchedEffect
                onRefreshOtaStatus()
            }
        }
    }

    val displayFw = ota.currentVersion.ifBlank { fwVersion.ifBlank { "—" } }
    val otaStatusText = when {
        !ota.error.isNullOrBlank() -> "Ошибка: ${ota.error}"
        ota.state == "checking" || localCheckingOta -> "Проверка обновлений..."
        ota.state == "downloading" -> "Загрузка прошивки: ${ota.progress}%"
        ota.state == "verifying" -> "Проверка целостности..."
        ota.state == "installing" -> "Установка прошивки: ${ota.progress}%"
        ota.state == "rolling_back" -> "Откат прошивки..."
        ota.rebootRequired -> "Обновление установлено. Требуется перезагрузка."
        ota.updateAvailable && !ota.latestVersion.isNullOrBlank() -> {
            val sz = if (ota.assetSize > 0L) " (${formatMb(ota.assetSize)})" else ""
            "Доступна новая версия v${ota.latestVersion}$sz"
        }
        ota.state == "up_to_date" || ota.state == "installed" -> "Установлена актуальная версия v$displayFw"
        ota.state == "rolled_back" -> "Выполнен откат до версии v$displayFw"
        ota.message.isNotBlank() -> ota.message
        else -> null
    }

    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = palette.cardBg,
        contentPadding = PaddingValues(18.dp)
    ) {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            // === Section 1: Speaker Firmware (OTA) ===
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.SystemUpdate,
                    tint = palette.accent,
                    size = 40.dp,
                    iconSize = 20.dp
                )
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Прошивка колонки (OTA)",
                        color = TypeUI.TextPrimary,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 16.sp
                    )
                    Text(
                        text = "Текущая версия v$displayFw",
                        color = palette.accent,
                        fontWeight = FontWeight.Medium,
                        fontSize = 13.sp
                    )
                }
            }

            if (otaStatusText != null) {
                Text(
                    text = otaStatusText,
                    color = if (!ota.error.isNullOrBlank()) TypeUI.Destructive else TypeUI.TextSecondary,
                    fontSize = 13.sp,
                    lineHeight = 18.sp
                )
            }

            if (ota.updateAvailable && !ota.changelog.isNullOrBlank()) {
                TextButton(
                    onClick = { showChangelog = !showChangelog },
                    contentPadding = PaddingValues(horizontal = 4.dp, vertical = 0.dp)
                ) {
                    Text(
                        text = if (showChangelog) "Скрыть список изменений" else "Что нового",
                        color = palette.accent,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Medium
                    )
                }
                if (showChangelog) {
                    Text(
                        text = ota.changelog.trim(),
                        color = TypeUI.TextSecondary,
                        fontSize = 12.sp,
                        lineHeight = 17.sp
                    )
                }
            }

            when {
                ota.isBusy && ota.state != "checking" -> {
                    LinearProgressIndicator(
                        progress = { (ota.progress / 100f).coerceIn(0f, 1f) },
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(6.dp)
                            .clip(RoundedCornerShape(TypeUI.RadiusPill)),
                        color = palette.accent,
                        trackColor = TypeUI.SwitchTrackOff
                    )
                }
                ota.updateAvailable -> {
                    Button(
                        onClick = { showApplyDialog = true },
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        colors = ButtonDefaults.buttonColors(
                            containerColor = palette.accent,
                            contentColor = palette.onAccent
                        )
                    ) {
                        Icon(Icons.Rounded.Download, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Обновить до v${ota.latestVersion ?: "новой"}", fontWeight = FontWeight.SemiBold)
                    }
                }
                ota.rebootRequired -> {
                    Button(
                        onClick = onRebootNow,
                        modifier = Modifier.fillMaxWidth().height(46.dp),
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        colors = ButtonDefaults.buttonColors(
                            containerColor = palette.accent,
                            contentColor = palette.onAccent
                        )
                    ) {
                        Icon(Icons.Rounded.RestartAlt, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Перезагрузить колонку", fontWeight = FontWeight.SemiBold)
                    }
                }
                else -> {
                    FilledTonalButton(
                        enabled = !isCheckingOtaNow && !ota.isBusy,
                        modifier = Modifier.fillMaxWidth().height(46.dp),
                        onClick = {
                            if (!localCheckingOta && !ota.isBusy) {
                                localCheckingOta = true
                                onCheckOta()
                            }
                        },
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        colors = ButtonDefaults.filledTonalButtonColors(
                            containerColor = palette.accent.copy(alpha = 0.16f),
                            contentColor = palette.accent
                        )
                    ) {
                        if (isCheckingOtaNow) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(16.dp),
                                strokeWidth = 2.dp,
                                color = palette.accent
                            )
                        } else {
                            Icon(Icons.Rounded.Refresh, contentDescription = null, modifier = Modifier.size(18.dp))
                        }
                        Spacer(Modifier.width(6.dp))
                        Text("Проверить обновления колонки", fontWeight = FontWeight.SemiBold)
                    }
                }
            }

            if (ota.rollbackAvailable && !ota.isBusy) {
                OutlinedButton(
                    onClick = { showRollbackDialog = true },
                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                    border = BorderStroke(1.dp, TypeUI.Hairline)
                ) {
                    Icon(Icons.Rounded.History, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Откат на прошлую версию", color = TypeUI.TextPrimary)
                }
            }

            HorizontalDivider(
                modifier = Modifier.padding(vertical = 4.dp),
                color = TypeUI.Hairline
            )

            // === Section 2: Android App ===
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.InstallMobile,
                    tint = palette.accent,
                    size = 40.dp,
                    iconSize = 20.dp
                )
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Приложение AtriOS Control",
                        color = TypeUI.TextPrimary,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 16.sp
                    )
                    Text(
                        text = "Версия v$curAppVer",
                        color = palette.accent,
                        fontWeight = FontWeight.Medium,
                        fontSize = 13.sp
                    )
                }
            }

            if (appUpdateStatusMsg != null) {
                Text(
                    text = appUpdateStatusMsg,
                    color = TypeUI.TextSecondary,
                    fontSize = 13.sp,
                    lineHeight = 18.sp
                )
            }

            if (availableAppUpdate != null) {
                if (appUpdateProgress != null) {
                    LinearProgressIndicator(
                        progress = { appUpdateProgress.coerceIn(0f, 1f) },
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(6.dp)
                            .clip(RoundedCornerShape(TypeUI.RadiusPill)),
                        color = palette.accent,
                        trackColor = TypeUI.SwitchTrackOff
                    )
                    Text(
                        text = "Загрузка APK: ${(appUpdateProgress * 100).toInt()}%",
                        color = TypeUI.TextSecondary,
                        fontSize = 12.sp
                    )
                } else {
                    Button(
                        onClick = { onDownloadAndInstallApp(availableAppUpdate) },
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        colors = ButtonDefaults.buttonColors(
                            containerColor = palette.accent,
                            contentColor = palette.onAccent
                        )
                    ) {
                        Icon(Icons.Rounded.Download, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Обновить до v${availableAppUpdate.version}", fontWeight = FontWeight.SemiBold)
                    }
                }
            } else {
                FilledTonalButton(
                    enabled = !checkingAppUpdate,
                    onClick = onCheckAppUpdate,
                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                    colors = ButtonDefaults.filledTonalButtonColors(
                        containerColor = palette.accent.copy(alpha = 0.16f),
                        contentColor = palette.accent
                    )
                ) {
                    if (checkingAppUpdate) {
                        CircularProgressIndicator(
                            modifier = Modifier.size(16.dp),
                            strokeWidth = 2.dp,
                            color = palette.accent
                        )
                    } else {
                        Icon(Icons.Rounded.Refresh, contentDescription = null, modifier = Modifier.size(18.dp))
                    }
                    Spacer(Modifier.width(6.dp))
                    Text("Проверить обновления приложения", fontWeight = FontWeight.SemiBold)
                }
            }
        }
    }

    if (showApplyDialog) {
        AlertDialog(
            onDismissRequest = { showApplyDialog = false },
            containerColor = palette.surfaceBg,
            title = { Text("Установить обновление ${ota.latestVersion ?: ""}?", color = TypeUI.TextPrimary) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        "Колонка загрузит образ, проверит контрольную сумму и создаст резервную копию текущей прошивки для автоматического отката при сбое.",
                        color = TypeUI.TextSecondary
                    )
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(checked = autoReboot, onCheckedChange = { autoReboot = it })
                        Text("Перезагрузить автоматически после установки", color = TypeUI.TextPrimary)
                    }
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        showApplyDialog = false
                        onApplyOta(autoReboot)
                    },
                    shape = RoundedCornerShape(TypeUI.RadiusPill)
                ) { Text("Установить") }
            },
            dismissButton = {
                TextButton(onClick = { showApplyDialog = false }) { Text("Отмена") }
            }
        )
    }

    if (showRollbackDialog) {
        AlertDialog(
            onDismissRequest = { showRollbackDialog = false },
            containerColor = palette.surfaceBg,
            title = { Text("Откатить прошивку?", color = TypeUI.TextPrimary) },
            text = {
                Text(
                    "Будут восстановлены резервные копии предыдущей версии прошивки. После отката колонка перезагрузится.",
                    color = TypeUI.TextSecondary
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        showRollbackDialog = false
                        onRollbackOta(true)
                    },
                    shape = RoundedCornerShape(TypeUI.RadiusPill)
                ) { Text("Откатить и перезагрузить") }
            },
            dismissButton = {
                TextButton(onClick = { showRollbackDialog = false }) { Text("Отмена") }
            }
        )
    }
}

private fun formatMb(bytes: Long): String {
    if (bytes <= 0L) return "0 МБ"
    val mb = bytes / (1024.0 * 1024.0)
    return String.format(Locale.US, "%.1f МБ", mb)
}
