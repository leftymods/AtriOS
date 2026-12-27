package com.leftymods.atrios.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.leftymods.atrios.AppReleaseInfo
import com.leftymods.atrios.model.OtaStatus
import com.leftymods.atrios.ui.theme.AppPalette
import com.leftymods.atrios.ui.theme.TypeUI
import java.util.Locale

private val FIRMWARE_STEPS = listOf("Скачивание", "Проверка", "Бэкап", "Установка")
private val APP_STEPS = listOf("Загрузка", "Проверка", "Установка")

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
    var showErrorDetails by remember { mutableStateOf(false) }
    var localCheckingOta by remember { mutableStateOf(false) }
    var localStartingOta by remember { mutableStateOf(false) }
    var maxDownloadedBytes by remember(ota.latestVersion) { mutableLongStateOf(0L) }
    var maxProgressPct by remember(ota.latestVersion) { mutableIntStateOf(0) }

    val reducedMotion = rememberReducedMotion()

    LaunchedEffect(ota.state, ota.stage, ota.downloadedBytes, ota.progress, ota.error, ota.rebootRequired) {
        if (ota.isBusy || !ota.error.isNullOrBlank() || ota.rebootRequired) {
            localStartingOta = false
        }
        val activeTransfer = ota.stage == "downloading" || ota.state == "downloading"
        if (activeTransfer) {
            if (ota.downloadedBytes > maxDownloadedBytes) maxDownloadedBytes = ota.downloadedBytes
            if (ota.progress > maxProgressPct) maxProgressPct = ota.progress
        } else if (ota.state in setOf("idle", "available", "up_to_date", "error", "rolled_back")) {
            maxDownloadedBytes = 0L
            maxProgressPct = 0
        }
    }

    LaunchedEffect(ota.state, ota.updateAvailable, ota.lastCheckTs) {
        if (ota.state != "checking" &&
            (ota.updateAvailable || ota.state in setOf("up_to_date", "available", "error", "installed", "rolled_back"))
        ) {
            localCheckingOta = false
        }
    }

    LaunchedEffect(ota.error) {
        if (ota.error.isNullOrBlank()) showErrorDetails = false
    }

    val isCheckingOtaNow = localCheckingOta || ota.state == "checking"
    LaunchedEffect(ota.state, localCheckingOta, localStartingOta) {
        if (isCheckingOtaNow && !ota.updateAvailable) {
            repeat(12) {
                kotlinx.coroutines.delay(2500L)
                if (ota.updateAvailable || (ota.state != "checking" && !localCheckingOta)) return@LaunchedEffect
                onRefreshOtaStatus()
            }
            localCheckingOta = false
        } else if (localStartingOta) {
            repeat(30) {
                onRefreshOtaStatus()
                kotlinx.coroutines.delay(1500L)
                if (ota.isBusy || !ota.error.isNullOrBlank() || ota.rebootRequired) {
                    localStartingOta = false
                    return@LaunchedEffect
                }
            }
            localStartingOta = false
        } else if (ota.isBusy && ota.state != "checking") {
            repeat(144) {
                kotlinx.coroutines.delay(2500L)
                if (!ota.isBusy) return@LaunchedEffect
                onRefreshOtaStatus()
            }
        }
    }

    val displayFw = ota.currentVersion.ifBlank { fwVersion.ifBlank { "—" } }
    val isAutoRebooting = ota.state == "installed" &&
        !ota.rebootRequired &&
        ota.message.contains("rebooting", ignoreCase = true)

    val effectiveStage = when {
        !ota.error.isNullOrBlank() -> "error"
        isAutoRebooting -> "rebooting"
        isCheckingOtaNow -> "checking"
        ota.stage == "backing_up" -> "backing_up"
        ota.stage == "verifying" || ota.state == "verifying" -> "verifying"
        ota.stage == "rolling_back" || ota.state == "rolling_back" -> "rolling_back"
        localStartingOta || ota.stage == "downloading" || ota.state == "downloading" -> "downloading"
        ota.stage == "installing" || ota.state == "installing" -> "installing"
        ota.rebootRequired -> "reboot_required"
        ota.updateAvailable && !ota.latestVersion.isNullOrBlank() -> "available"
        ota.state == "up_to_date" || ota.state == "installed" -> "up_to_date"
        ota.state == "rolled_back" -> "rolled_back"
        else -> "idle"
    }

    val stableDownloadedBytes = maxOf(ota.downloadedBytes, maxDownloadedBytes)
    val stableProgressPct = maxOf(ota.progress, maxProgressPct)
    val downloadFraction = remember(stableDownloadedBytes, ota.assetSize, stableProgressPct) {
        when {
            ota.assetSize > 0L && stableDownloadedBytes > 0L ->
                (stableDownloadedBytes.toFloat() / ota.assetSize.toFloat()).coerceIn(0f, 1f)
            else -> ((stableProgressPct - 5f) / 70f).coerceIn(0f, 1f)
        }
    }
    val backupFraction = ((ota.progress - 80f) / 5f).coerceIn(0.15f, 1f)
    val installFraction = ((ota.progress - 85f) / 13f).coerceIn(0.08f, 1f)

    val barTarget = when (effectiveStage) {
        "downloading" -> downloadFraction
        "backing_up" -> backupFraction
        "installing" -> installFraction
        "reboot_required" -> 1f
        else -> (ota.progress / 100f).coerceIn(0f, 1f)
    }
    val animatedProgress by animateFloatAsState(
        targetValue = barTarget,
        animationSpec = if (reducedMotion) snap() else tween(320, easing = FastOutSlowInEasing),
        label = "otaProgress"
    )

    val dlPct = (downloadFraction * 100).toInt().coerceIn(0, 100)
    val instPct = (installFraction * 100).toInt().coerceIn(0, 100)

    val (badgeLabel, badgeColor, badgeSpinner) = when (effectiveStage) {
        "error" -> Triple("Ошибка", TypeUI.Destructive, false)
        "checking" -> Triple("Проверка", palette.accent, true)
        "downloading" -> Triple("$dlPct%", palette.accent, false)
        "verifying" -> Triple("Проверка", palette.accent, true)
        "backing_up" -> Triple("Бэкап", palette.accent, false)
        "installing" -> Triple("$instPct%", palette.accent, false)
        "rolling_back" -> Triple("Откат", TypeUI.Warning, true)
        "reboot_required" -> Triple("Перезагрузка", TypeUI.Warning, false)
        "rebooting" -> Triple("Перезагрузка", palette.accent, true)
        "available" -> Triple("v${ota.latestVersion}", palette.accent, false)
        "up_to_date" -> Triple("Актуально", TypeUI.Success, false)
        "rolled_back" -> Triple("Откат", TypeUI.Warning, false)
        else -> Triple(null, TypeUI.TextSecondary, false)
    }

    val isBusyStage = effectiveStage in setOf("downloading", "verifying", "backing_up", "installing", "rolling_back", "rebooting")
    val activeStepIndex = when (effectiveStage) {
        "downloading" -> 0
        "verifying" -> 1
        "backing_up" -> 2
        "installing" -> 3
        else -> -1
    }

    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = palette.cardBg,
        contentPadding = PaddingValues(TypeUI.SpaceMd)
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
                        text = "Прошивка колонки",
                        color = TypeUI.TextPrimary,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 16.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    Text(
                        text = "Версия v$displayFw",
                        color = TypeUI.TextSecondary,
                        fontWeight = FontWeight.Medium,
                        fontSize = 13.sp
                    )
                }
                if (badgeLabel != null) {
                    OtaStatusPill(
                        label = badgeLabel,
                        color = badgeColor,
                        showSpinner = badgeSpinner
                    )
                }
            }

            HorizontalDivider(color = TypeUI.Hairline)

            when (effectiveStage) {
                "error" -> {
                    OtaErrorBox(
                        rawError = ota.error.orEmpty(),
                        expanded = showErrorDetails,
                        onToggleExpand = { showErrorDetails = !showErrorDetails }
                    )
                }
                "checking" -> {
                    Text(
                        text = "Ищем новую версию прошивки...",
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp,
                        lineHeight = 18.sp
                    )
                }
                "available" -> {
                    val sz = if (ota.assetSize > 0L) " · ${formatMbRu(ota.assetSize)}" else ""
                    Text(
                        text = "Доступна версия v${ota.latestVersion}$sz",
                        color = TypeUI.TextPrimary,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.Medium
                    )
                    if (ota.changelog.isNotBlank()) {
                        Row(
                            modifier = Modifier
                                .clip(RoundedCornerShape(TypeUI.RadiusSm))
                                .clickable { showChangelog = !showChangelog }
                                .padding(vertical = 2.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(4.dp)
                        ) {
                            Text(
                                text = if (showChangelog) "Скрыть изменения" else "Что нового",
                                color = palette.accent,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.Medium
                            )
                            Icon(
                                imageVector = if (showChangelog) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                                contentDescription = null,
                                tint = palette.accent,
                                modifier = Modifier.size(18.dp)
                            )
                        }
                        AnimatedVisibility(
                            visible = showChangelog,
                            enter = atriExpandIn(reducedMotion),
                            exit = atriExpandOut(reducedMotion)
                        ) {
                            OtaChangelogBox(text = ota.changelog.trim())
                        }
                    }
                }
                "downloading", "verifying", "backing_up", "installing" -> {
                    val stageTitle = when (effectiveStage) {
                        "downloading" -> "Скачивание прошивки"
                        "verifying" -> "Проверка контрольной суммы"
                        "backing_up" -> "Резервная копия текущей системы"
                        else -> "Установка обновления"
                    }
                    val stageMeta = when {
                        effectiveStage == "downloading" && stableDownloadedBytes > 0L && ota.assetSize > 0L ->
                            "${formatMbRu(stableDownloadedBytes)} / ${formatMbRu(ota.assetSize)}"
                        effectiveStage == "downloading" && localStartingOta -> "Подготовка…"
                        effectiveStage == "downloading" -> "$dlPct%"
                        effectiveStage == "installing" -> "$instPct%"
                        else -> null
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            text = stageTitle,
                            color = TypeUI.TextPrimary,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.Medium,
                            modifier = Modifier.weight(1f)
                        )
                        if (stageMeta != null) {
                            Spacer(Modifier.width(8.dp))
                            Text(
                                text = stageMeta,
                                color = TypeUI.TextSecondary,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Medium
                            )
                        }
                    }
                    OtaStageStepper(
                        steps = FIRMWARE_STEPS,
                        activeIndex = activeStepIndex,
                        isError = false,
                        accent = palette.accent
                    )
                }
                "rolling_back" -> {
                    Text(
                        text = "Восстановление предыдущей версии прошивки...",
                        color = TypeUI.Warning,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Medium
                    )
                }
                "reboot_required" -> {
                    Text(
                        text = "Обновление установлено. Перезагрузите колонку для применения.",
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp,
                        lineHeight = 18.sp
                    )
                }
                "rebooting" -> {
                    Text(
                        text = "Колонка перезагружается. Это займёт около минуты.",
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp,
                        lineHeight = 18.sp
                    )
                }
                "up_to_date" -> {
                    Text(
                        text = "Установлена последняя версия v$displayFw",
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp
                    )
                }
                "rolled_back" -> {
                    Text(
                        text = "Возвращена предыдущая версия v$displayFw",
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp
                    )
                }
                else -> {
                    Text(
                        text = "Проверьте наличие новых версий прошивки.",
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp
                    )
                }
            }

            OtaActionSlot {
                when {
                    isBusyStage -> {
                        Column(
                            modifier = Modifier.fillMaxWidth(),
                            verticalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            val barMod = Modifier
                                .fillMaxWidth()
                                .height(6.dp)
                                .clip(RoundedCornerShape(TypeUI.RadiusPill))
                            val barColor = if (effectiveStage == "rolling_back") TypeUI.Warning else palette.accent
                            if (effectiveStage in setOf("verifying", "rolling_back", "rebooting") ||
                                (effectiveStage == "downloading" && downloadFraction <= 0f)
                            ) {
                                LinearProgressIndicator(
                                    modifier = barMod,
                                    color = barColor,
                                    trackColor = TypeUI.SwitchTrackOff
                                )
                            } else {
                                LinearProgressIndicator(
                                    progress = { animatedProgress },
                                    modifier = barMod,
                                    color = barColor,
                                    trackColor = TypeUI.SwitchTrackOff
                                )
                            }
                            Text(
                                text = if (effectiveStage == "rebooting") {
                                    "Ожидание запуска колонки..."
                                } else {
                                    "Не отключайте питание колонки"
                                },
                                color = TypeUI.TextSecondary,
                                fontSize = 12.sp
                            )
                        }
                    }
                    effectiveStage == "available" -> {
                        Button(
                            onClick = { showApplyDialog = true },
                            modifier = Modifier.fillMaxWidth().height(48.dp),
                            shape = RoundedCornerShape(TypeUI.RadiusPill),
                            colors = ButtonDefaults.buttonColors(
                                containerColor = palette.accent,
                                contentColor = palette.onAccent
                            )
                        ) {
                            Icon(Icons.Rounded.Download, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(8.dp))
                            Text("Обновить до v${ota.latestVersion}", fontWeight = FontWeight.SemiBold)
                        }
                    }
                    effectiveStage == "reboot_required" -> {
                        Button(
                            onClick = onRebootNow,
                            modifier = Modifier.fillMaxWidth().height(48.dp),
                            shape = RoundedCornerShape(TypeUI.RadiusPill),
                            colors = ButtonDefaults.buttonColors(
                                containerColor = palette.accent,
                                contentColor = palette.onAccent
                            )
                        ) {
                            Icon(Icons.Rounded.RestartAlt, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(8.dp))
                            Text("Перезагрузить сейчас", fontWeight = FontWeight.SemiBold)
                        }
                    }
                    effectiveStage == "error" -> {
                        Button(
                            onClick = {
                                if (ota.updateAvailable && !ota.latestVersion.isNullOrBlank()) {
                                    showApplyDialog = true
                                } else {
                                    localCheckingOta = true
                                    onCheckOta()
                                }
                            },
                            modifier = Modifier.fillMaxWidth().height(48.dp),
                            shape = RoundedCornerShape(TypeUI.RadiusPill),
                            colors = ButtonDefaults.buttonColors(
                                containerColor = palette.accent,
                                contentColor = palette.onAccent
                            )
                        ) {
                            Icon(Icons.Rounded.Refresh, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(8.dp))
                            Text("Повторить", fontWeight = FontWeight.SemiBold)
                        }
                    }
                    else -> {
                        FilledTonalButton(
                            enabled = !isCheckingOtaNow && !ota.isBusy,
                            modifier = Modifier.fillMaxWidth().height(48.dp),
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
                            Spacer(Modifier.width(8.dp))
                            Text(
                                text = if (effectiveStage == "up_to_date") "Проверить снова" else "Проверить обновления",
                                fontWeight = FontWeight.SemiBold
                            )
                        }
                    }
                }
            }

            if (ota.rollbackAvailable && !ota.isBusy && !isAutoRebooting) {
                OutlinedButton(
                    onClick = { showRollbackDialog = true },
                    modifier = Modifier.fillMaxWidth().height(44.dp),
                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                    border = BorderStroke(1.dp, TypeUI.Hairline)
                ) {
                    Icon(
                        imageVector = Icons.Rounded.History,
                        contentDescription = null,
                        tint = TypeUI.TextSecondary,
                        modifier = Modifier.size(18.dp)
                    )
                    Spacer(Modifier.width(8.dp))
                    Text("Откатить на прошлую версию", color = TypeUI.TextSecondary, fontWeight = FontWeight.Medium)
                }
            }
        }
    }

    if (showApplyDialog) {
        AlertDialog(
            onDismissRequest = { showApplyDialog = false },
            containerColor = palette.surfaceBg,
            shape = RoundedCornerShape(TypeUI.RadiusCard),
            title = {
                Text(
                    "Установить обновление v${ota.latestVersion ?: ""}?",
                    color = TypeUI.TextPrimary,
                    fontWeight = FontWeight.SemiBold
                )
            },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        "Колонка загрузит образ, проверит контрольную сумму и создаст резервную копию текущей прошивки для автоматического отката при сбое.",
                        color = TypeUI.TextSecondary,
                        fontSize = 14.sp,
                        lineHeight = 20.sp
                    )
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(TypeUI.RadiusSm))
                            .clickable { autoReboot = !autoReboot }
                            .padding(vertical = 2.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Checkbox(
                            checked = autoReboot,
                            onCheckedChange = { autoReboot = it },
                            colors = CheckboxDefaults.colors(
                                checkedColor = palette.accent,
                                checkmarkColor = palette.onAccent,
                                uncheckedColor = TypeUI.TextSecondary
                            )
                        )
                        Text(
                            "Перезагрузить автоматически после установки",
                            color = TypeUI.TextPrimary,
                            fontSize = 14.sp
                        )
                    }
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        showApplyDialog = false
                        localStartingOta = true
                        maxDownloadedBytes = 0L
                        maxProgressPct = 0
                        onApplyOta(autoReboot)
                    },
                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                    colors = ButtonDefaults.buttonColors(
                        containerColor = palette.accent,
                        contentColor = palette.onAccent
                    )
                ) { Text("Установить", fontWeight = FontWeight.SemiBold) }
            },
            dismissButton = {
                TextButton(onClick = { showApplyDialog = false }) {
                    Text("Отмена", color = TypeUI.TextSecondary)
                }
            }
        )
    }

    if (showRollbackDialog) {
        AlertDialog(
            onDismissRequest = { showRollbackDialog = false },
            containerColor = palette.surfaceBg,
            shape = RoundedCornerShape(TypeUI.RadiusCard),
            title = {
                Text(
                    "Откатить прошивку?",
                    color = TypeUI.TextPrimary,
                    fontWeight = FontWeight.SemiBold
                )
            },
            text = {
                Text(
                    "Будут восстановлены резервные копии предыдущей версии прошивки. После отката колонка перезагрузится.",
                    color = TypeUI.TextSecondary,
                    fontSize = 14.sp,
                    lineHeight = 20.sp
                )
            },
            confirmButton = {
                Button(
                    onClick = {
                        showRollbackDialog = false
                        onRollbackOta(true)
                    },
                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                    colors = ButtonDefaults.buttonColors(
                        containerColor = TypeUI.Destructive,
                        contentColor = Color.White
                    )
                ) { Text("Откатить и перезагрузить", fontWeight = FontWeight.SemiBold) }
            },
            dismissButton = {
                TextButton(onClick = { showRollbackDialog = false }) {
                    Text("Отмена", color = TypeUI.TextSecondary)
                }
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
    var showErrorDetails by remember { mutableStateOf(false) }
    val reducedMotion = rememberReducedMotion()

    val isErrorMsg = appUpdateStatusMsg != null &&
        (appUpdateStatusMsg.contains("Ошибка", ignoreCase = true) ||
            appUpdateStatusMsg.contains("Не удалось", ignoreCase = true))

    val isDownloading = availableAppUpdate != null && appUpdateProgress != null
    val isVerifying = isDownloading && (appUpdateProgress ?: 0f) >= 0.99f
    val dlFraction = (appUpdateProgress ?: 0f).coerceIn(0f, 1f)
    val dlPct = (dlFraction * 100).toInt().coerceIn(0, 100)

    val animatedProgress by animateFloatAsState(
        targetValue = dlFraction,
        animationSpec = if (reducedMotion) snap() else tween(260, easing = FastOutSlowInEasing),
        label = "appUpdateProgress"
    )

    val (badgeLabel, badgeColor, badgeSpinner) = when {
        checkingAppUpdate -> Triple("Проверка", palette.accent, true)
        isVerifying -> Triple("Проверка", palette.accent, true)
        isDownloading -> Triple("$dlPct%", palette.accent, false)
        isErrorMsg -> Triple("Ошибка", TypeUI.Destructive, false)
        availableAppUpdate != null -> Triple("v${availableAppUpdate.version}", palette.accent, false)
        appUpdateStatusMsg != null && appUpdateStatusMsg.contains("актуальн", ignoreCase = true) ->
            Triple("Актуально", TypeUI.Success, false)
        else -> Triple(null, TypeUI.TextSecondary, false)
    }

    AtriSurfaceCard(
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = palette.cardBg,
        contentPadding = PaddingValues(TypeUI.SpaceMd)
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
                        fontSize = 16.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    Text(
                        text = "Версия v$curAppVer",
                        color = TypeUI.TextSecondary,
                        fontWeight = FontWeight.Medium,
                        fontSize = 13.sp
                    )
                }
                if (badgeLabel != null) {
                    OtaStatusPill(
                        label = badgeLabel,
                        color = badgeColor,
                        showSpinner = badgeSpinner
                    )
                }
            }

            HorizontalDivider(color = TypeUI.Hairline)

            when {
                isDownloading && availableAppUpdate != null -> {
                    val totalSize = availableAppUpdate.apkSize
                    val meta = when {
                        isVerifying -> "SHA-256 и подпись"
                        totalSize > 0L -> "${formatMbRu((totalSize * dlFraction).toLong())} / ${formatMbRu(totalSize)}"
                        else -> "$dlPct%"
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text(
                            text = if (isVerifying) "Проверка файла обновления" else "Загрузка обновления",
                            color = TypeUI.TextPrimary,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.Medium,
                            modifier = Modifier.weight(1f)
                        )
                        Spacer(Modifier.width(8.dp))
                        Text(
                            text = meta,
                            color = TypeUI.TextSecondary,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.Medium
                        )
                    }
                    OtaStageStepper(
                        steps = APP_STEPS,
                        activeIndex = if (isVerifying) 1 else 0,
                        isError = false,
                        accent = palette.accent
                    )
                }
                isErrorMsg && appUpdateStatusMsg != null -> {
                    OtaErrorBox(
                        rawError = appUpdateStatusMsg,
                        expanded = showErrorDetails,
                        onToggleExpand = { showErrorDetails = !showErrorDetails }
                    )
                }
                availableAppUpdate != null -> {
                    val sz = if (availableAppUpdate.apkSize > 0L) " · ${formatMbRu(availableAppUpdate.apkSize)}" else ""
                    Text(
                        text = "Доступна версия v${availableAppUpdate.version}$sz",
                        color = TypeUI.TextPrimary,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.Medium
                    )
                }
                appUpdateStatusMsg != null -> {
                    Text(
                        text = appUpdateStatusMsg,
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp,
                        lineHeight = 18.sp
                    )
                }
                else -> {
                    Text(
                        text = "Проверьте наличие новых версий приложения.",
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp
                    )
                }
            }

            OtaActionSlot {
                when {
                    isDownloading -> {
                        val barMod = Modifier
                            .fillMaxWidth()
                            .height(6.dp)
                            .clip(RoundedCornerShape(TypeUI.RadiusPill))
                        Column(
                            modifier = Modifier.fillMaxWidth(),
                            verticalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            if (isVerifying || dlFraction <= 0f) {
                                LinearProgressIndicator(
                                    modifier = barMod,
                                    color = palette.accent,
                                    trackColor = TypeUI.SwitchTrackOff
                                )
                            } else {
                                LinearProgressIndicator(
                                    progress = { animatedProgress },
                                    modifier = barMod,
                                    color = palette.accent,
                                    trackColor = TypeUI.SwitchTrackOff
                                )
                            }
                            Text(
                                text = if (isVerifying) {
                                    "После проверки откроется установщик"
                                } else {
                                    "Не закрывайте приложение до окончания загрузки"
                                },
                                color = TypeUI.TextSecondary,
                                fontSize = 12.sp
                            )
                        }
                    }
                    availableAppUpdate != null -> {
                        Button(
                            onClick = { onDownloadAndInstallApp(availableAppUpdate) },
                            modifier = Modifier.fillMaxWidth().height(48.dp),
                            shape = RoundedCornerShape(TypeUI.RadiusPill),
                            colors = ButtonDefaults.buttonColors(
                                containerColor = palette.accent,
                                contentColor = palette.onAccent
                            )
                        ) {
                            Icon(Icons.Rounded.Download, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(8.dp))
                            Text("Обновить до v${availableAppUpdate.version}", fontWeight = FontWeight.SemiBold)
                        }
                    }
                    else -> {
                        FilledTonalButton(
                            enabled = !checkingAppUpdate,
                            onClick = onCheckAppUpdate,
                            modifier = Modifier.fillMaxWidth().height(48.dp),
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
                            Spacer(Modifier.width(8.dp))
                            Text(
                                text = if (isErrorMsg) "Повторить проверку" else "Проверить обновления",
                                fontWeight = FontWeight.SemiBold
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun OtaStatusPill(
    label: String,
    color: Color,
    showSpinner: Boolean = false
) {
    Surface(
        shape = RoundedCornerShape(TypeUI.RadiusPill),
        color = color.copy(alpha = 0.14f),
        border = BorderStroke(1.dp, color.copy(alpha = 0.28f))
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(5.dp)
        ) {
            if (showSpinner) {
                CircularProgressIndicator(
                    modifier = Modifier.size(11.dp),
                    strokeWidth = 1.6.dp,
                    color = color
                )
            }
            Text(
                text = label,
                color = color,
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1
            )
        }
    }
}

@Composable
private fun OtaStageStepper(
    steps: List<String>,
    activeIndex: Int,
    isError: Boolean,
    accent: Color
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        steps.forEachIndexed { idx, label ->
            val barColor = when {
                idx < activeIndex -> TypeUI.Success
                idx == activeIndex && isError -> TypeUI.Destructive
                idx == activeIndex -> accent
                else -> TypeUI.SwitchTrackOff
            }
            val textColor = when {
                idx < activeIndex -> TypeUI.Success
                idx == activeIndex && isError -> TypeUI.Destructive
                idx == activeIndex -> TypeUI.TextPrimary
                else -> TypeUI.TextSecondary.copy(alpha = 0.7f)
            }
            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(3.dp)
                        .clip(RoundedCornerShape(TypeUI.RadiusPill))
                        .background(barColor)
                )
                Text(
                    text = label,
                    color = textColor,
                    fontSize = 10.sp,
                    fontWeight = if (idx == activeIndex) FontWeight.SemiBold else FontWeight.Normal,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}

@Composable
private fun OtaActionSlot(content: @Composable BoxScope.() -> Unit) {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp),
        contentAlignment = Alignment.Center,
        content = content
    )
}

@Composable
private fun OtaChangelogBox(text: String) {
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(TypeUI.RadiusSm),
        color = TypeUI.SurfaceElevated,
        border = BorderStroke(1.dp, TypeUI.Hairline)
    ) {
        Text(
            text = text,
            color = TypeUI.TextSecondary,
            fontSize = 12.sp,
            lineHeight = 17.sp,
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = 160.dp)
                .verticalScroll(rememberScrollState())
                .padding(12.dp)
        )
    }
}

@Composable
private fun OtaErrorBox(
    rawError: String,
    expanded: Boolean,
    onToggleExpand: () -> Unit
) {
    val friendly = mapOtaErrorRu(rawError)
    val showRawToggle = rawError.isNotBlank() && rawError != friendly
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(TypeUI.RadiusSm),
        color = TypeUI.Destructive.copy(alpha = 0.10f),
        border = BorderStroke(1.dp, TypeUI.Destructive.copy(alpha = 0.28f))
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            Row(
                verticalAlignment = Alignment.Top,
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Icon(
                    imageVector = Icons.Rounded.ErrorOutline,
                    contentDescription = null,
                    tint = TypeUI.Destructive,
                    modifier = Modifier.size(18.dp).padding(top = 1.dp)
                )
                Text(
                    text = friendly,
                    color = TypeUI.TextPrimary,
                    fontSize = 13.sp,
                    lineHeight = 18.sp,
                    modifier = Modifier.weight(1f)
                )
            }
            if (showRawToggle) {
                Row(
                    modifier = Modifier
                        .clip(RoundedCornerShape(TypeUI.RadiusSm))
                        .clickable(onClick = onToggleExpand)
                        .padding(vertical = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(2.dp)
                ) {
                    Text(
                        text = if (expanded) "Скрыть детали" else "Подробнее",
                        color = TypeUI.Destructive,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium
                    )
                    Icon(
                        imageVector = if (expanded) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                        contentDescription = null,
                        tint = TypeUI.Destructive,
                        modifier = Modifier.size(16.dp)
                    )
                }
                if (expanded) {
                    Text(
                        text = rawError,
                        color = TypeUI.TextSecondary,
                        fontSize = 11.sp,
                        lineHeight = 15.sp
                    )
                }
            }
        }
    }
}

private fun mapOtaErrorRu(raw: String): String {
    val low = raw.lowercase(Locale.ROOT)
    return when {
        "enospc" in low || "insufficient" in low || "space" in low || "storage" in low ->
            "Недостаточно свободного места для обновления."
        "automatically rolled back" in low ->
            "Установка не удалась. Выполнен автоматический откат."
        "sha-256" in low || "sha256" in low || "checksum" in low || "mismatch" in low || "integrity" in low ->
            "Файл обновления повреждён при загрузке. Попробуйте снова."
        "signature" in low || "signed" in low ->
            "Подпись файла обновления не совпадает с установленной версией."
        "interrupted" in low ->
            "Предыдущее обновление было прервано."
        "timeout" in low || "timed out" in low || "connect" in low || "dns" in low || "resolve" in low || "network" in low || "http" in low ->
            "Нет связи с сервером обновлений. Проверьте интернет."
        else -> "Не удалось выполнить обновление."
    }
}

private fun formatMbRu(bytes: Long): String {
    if (bytes <= 0L) return "0 МБ"
    if (bytes < 102_400L) return "< 0,1 МБ"
    val mb = bytes / (1024.0 * 1024.0)
    return String.format(Locale.US, "%.1f МБ", mb).replace('.', ',')
}
