package com.leftymods.atrios.ui

import android.accounts.AccountManager
import android.annotation.SuppressLint
import android.app.Activity
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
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
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.leftymods.atrios.AtriAccountState
import com.leftymods.atrios.YandexDeviceAuthClient
import com.leftymods.atrios.model.YMusicStatus
import android.content.Intent
import android.net.Uri
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import com.leftymods.atrios.ui.theme.AppPalette
import com.leftymods.atrios.ui.theme.TypeUI

@Composable
fun IntegrationsScreen(
    accountState: AtriAccountState,
    accountBusy: Boolean,
    accountError: String?,
    currentDeviceId: String,
    currentSpeakerName: String,
    ymStatus: YMusicStatus,
    palette: AppPalette,
    onAccountRegister: (String, String) -> Unit,
    onAccountLogin: (String, String) -> Unit,
    onAccountSync: () -> Unit,
    onAccountLogout: () -> Unit,
    onBindCurrentSpeaker: () -> Unit,
    onUnbindSpeaker: (String) -> Unit,
    onYandexLoginToken: (String) -> Unit,
    onYandexLogout: () -> Unit,
    onToggleYnison: (Boolean) -> Unit = {},
    hasSavedYandexToken: Boolean = false,
    onYandexQuickReconnect: (() -> Unit)? = null,
    spotifyEnabled: Boolean = false,
    spotifyClientId: String = "",
    spotifyToken: String = "",
    soundCloudToken: String = "",
    onSaveSpotify: (enabled: Boolean, clientId: String, token: String) -> Unit = { _, _, _ -> },
    onSpotifyLogout: () -> Unit = {},
    onSaveSoundCloud: (token: String) -> Unit = {},
    onSoundCloudLogout: () -> Unit = {},
    onBack: (() -> Unit)? = null
) {
    var showYmWebView by remember { mutableStateOf(false) }
    var showYmDeviceCode by remember { mutableStateOf(false) }
    var musicDrawerExpanded by remember { mutableStateOf(true) }
    var atriCommandExpanded by remember { mutableStateOf(false) }
    var smartHomeExpanded by remember { mutableStateOf(false) }
    var geminiExpanded by remember { mutableStateOf(false) }
    var geminiEnabled by remember { mutableStateOf(false) }
    var geminiApiKey by remember { mutableStateOf("") }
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
    var showSpotifyDialog by remember { mutableStateOf(false) }
    var showSoundCloudDialog by remember { mutableStateOf(false) }
    var isRegisterMode by remember { mutableStateOf(false) }
    var confirmAccountLogout by remember { mutableStateOf(false) }
    var confirmYandexLogout by remember { mutableStateOf(false) }
    var username by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    val passwordFocusRequester = remember { FocusRequester() }
    val googleAccountLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { res ->
        if (res.resultCode == Activity.RESULT_OK) {
            val email = res.data?.getStringExtra(AccountManager.KEY_ACCOUNT_NAME)?.trim().orEmpty()
            if (email.isNotBlank()) {
                username = email
                runCatching { passwordFocusRequester.requestFocus() }
            }
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.background)
            .statusBarsPadding()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp)
    ) {
        AtriSheetHeader(title = "Аккаунт и интеграции", onBack = onBack)

        // 1. Zero-Knowledge AtriOS Account Card
        AtriSurfaceCard(
            shape = RoundedCornerShape(TypeUI.RadiusCard),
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
                        icon = Icons.Rounded.VerifiedUser,
                        tint = palette.accent,
                        size = 40.dp,
                        iconSize = 20.dp
                    )
                    Column(modifier = Modifier.weight(1f)) {
                        val idLabel = if (accountState.username.contains("@")) accountState.username else "@${accountState.username}"
                        Text(
                            text = if (accountState.loggedIn) "AtriOS ID · $idLabel" else "Аккаунт AtriOS",
                            color = TypeUI.TextPrimary,
                            fontSize = 16.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                        Text(
                            text = if (accountState.loggedIn) {
                                "Защищённое облако"
                            } else {
                                "Шифрование на устройстве · сервер не видит токены"
                            },
                            color = TypeUI.TextSecondary,
                            fontSize = 13.sp
                        )
                    }
                }

                if (!accountState.loggedIn) {
                    OutlinedButton(
                        onClick = {
                            val intent = AccountManager.newChooseAccountIntent(
                                null,
                                null,
                                arrayOf("com.google"),
                                null,
                                null,
                                null,
                                null
                            )
                            googleAccountLauncher.launch(intent)
                        },
                        enabled = !accountBusy,
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        border = BorderStroke(1.dp, TypeUI.Hairline),
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Icon(Icons.Rounded.Email, contentDescription = null, tint = palette.accent, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(8.dp))
                        Text("Войти через Google (выбрать почту)", color = TypeUI.TextPrimary, fontWeight = FontWeight.Medium)
                    }
                    OutlinedTextField(
                        value = username,
                        onValueChange = { username = it },
                        label = { Text("Почта Google или логин") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                    var showPassword by remember { mutableStateOf(false) }
                    OutlinedTextField(
                        value = password,
                        onValueChange = { password = it },
                        label = { Text("Мастер-пароль") },
                        visualTransformation = if (showPassword) VisualTransformation.None else PasswordVisualTransformation(),
                        keyboardOptions = KeyboardOptions(
                            keyboardType = KeyboardType.Password,
                            autoCorrectEnabled = false
                        ),
                        trailingIcon = {
                            IconButton(onClick = { showPassword = !showPassword }) {
                                Icon(
                                    imageVector = if (showPassword) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                                    contentDescription = if (showPassword) "Скрыть пароль" else "Показать пароль",
                                    tint = TypeUI.TextSecondary
                                )
                            }
                        },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth().focusRequester(passwordFocusRequester)
                    )
                    if (username.isNotEmpty() && (username.trim().length < 3 || password.length < 6)) {
                        Text(
                            "Логин — от 3 символов, мастер-пароль — от 6 символов",
                            color = TypeUI.TextSecondary,
                            fontSize = 11.sp
                        )
                    }
                    if (!accountError.isNullOrBlank()) {
                        Text(accountError, color = TypeUI.Destructive, fontSize = 12.sp)
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        Button(
                            onClick = {
                                if (isRegisterMode) onAccountRegister(username, password)
                                else onAccountLogin(username, password)
                            },
                            enabled = !accountBusy && username.trim().length >= 3 && password.length >= 6,
                            shape = RoundedCornerShape(TypeUI.RadiusPill),
                            modifier = Modifier.weight(1f),
                            colors = ButtonDefaults.buttonColors(
                                containerColor = palette.accent,
                                contentColor = palette.onAccent
                            )
                        ) {
                            if (accountBusy) {
                                CircularProgressIndicator(
                                    modifier = Modifier.size(16.dp),
                                    strokeWidth = 2.dp,
                                    color = palette.onAccent
                                )
                            } else {
                                Text(if (isRegisterMode) "Создать" else "Войти", fontWeight = FontWeight.SemiBold)
                            }
                        }
                        OutlinedButton(
                            onClick = { isRegisterMode = !isRegisterMode },
                            enabled = !accountBusy,
                            shape = RoundedCornerShape(TypeUI.RadiusPill),
                            border = BorderStroke(1.dp, TypeUI.Hairline)
                        ) {
                            Text(if (isRegisterMode) "Уже есть" else "Регистрация", color = TypeUI.TextPrimary)
                        }
                    }
                } else {
                    // Bound speakers section
                    val isBound = currentDeviceId.isNotBlank() && accountState.devices.any { it.deviceId == currentDeviceId }
                    if (currentDeviceId.isNotBlank()) {
                        Surface(
                            shape = RoundedCornerShape(16.dp),
                            color = palette.cardHighBg,
                            border = BorderStroke(1.dp, TypeUI.Hairline)
                        ) {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(horizontal = 14.dp, vertical = 10.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.SpaceBetween
                            ) {
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(
                                        text = currentSpeakerName.ifBlank { "AtriStation" },
                                        color = TypeUI.TextPrimary,
                                        fontSize = 15.sp,
                                        fontWeight = FontWeight.Medium
                                    )
                                    Text(
                                        text = if (isBound) "Привязана к аккаунту AtriOS" else "Не привязана к аккаунту",
                                        color = if (isBound) TypeUI.Success else TypeUI.TextSecondary,
                                        fontSize = 12.sp
                                    )
                                }
                                Spacer(Modifier.width(8.dp))
                                AtriPillButton(
                                    text = if (isBound) "Отвязать" else "Привязать",
                                    accentColor = if (isBound) TypeUI.Destructive else palette.accent,
                                    onClick = {
                                        if (!accountBusy) {
                                            if (isBound) onUnbindSpeaker(currentDeviceId) else onBindCurrentSpeaker()
                                        }
                                    }
                                )
                            }
                        }
                    }
                    if (!accountError.isNullOrBlank()) {
                        Text(accountError, color = TypeUI.Destructive, fontSize = 12.sp)
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        val syncSpin = if (accountBusy && !rememberReducedMotion()) {
                            val inf = rememberInfiniteTransition(label = "syncSpin")
                            val rot by inf.animateFloat(
                                initialValue = 0f,
                                targetValue = 360f,
                                animationSpec = infiniteRepeatable(
                                    animation = tween(900, easing = LinearEasing),
                                    repeatMode = RepeatMode.Restart
                                ),
                                label = "syncRot"
                            )
                            rot
                        } else 0f
                        OutlinedButton(
                            onClick = onAccountSync,
                            enabled = !accountBusy,
                            shape = RoundedCornerShape(TypeUI.RadiusPill),
                            border = BorderStroke(1.dp, TypeUI.Hairline),
                            modifier = Modifier.weight(1f)
                        ) {
                            Icon(
                                Icons.Rounded.Sync,
                                contentDescription = null,
                                tint = TypeUI.TextPrimary,
                                modifier = Modifier
                                    .size(16.dp)
                                    .graphicsLayer { rotationZ = syncSpin }
                            )
                            Spacer(Modifier.width(6.dp))
                            Text(
                                if (accountBusy) "Синхронизация..." else "Синхронизировать",
                                color = TypeUI.TextPrimary,
                                fontSize = 13.sp
                            )
                        }
                        OutlinedButton(
                            onClick = { confirmAccountLogout = true },
                            enabled = !accountBusy,
                            shape = RoundedCornerShape(TypeUI.RadiusPill),
                            border = BorderStroke(1.dp, TypeUI.Destructive.copy(alpha = 0.35f))
                        ) {
                            Text("Выйти", color = TypeUI.Destructive, fontSize = 13.sp)
                        }
                    }
                }
            }
        }

        // 2. Active Music Integration: Yandex Music (Ynison Connect)
        AtriSectionTitle(
            text = "Подключённые сервисы",
            subtitle = "Нажмите «Музыка», чтобы раскрыть все музыкальные интеграции"
        )

        AtriSurfaceCard(
            modifier = Modifier.clickable { musicDrawerExpanded = !musicDrawerExpanded },
            shape = RoundedCornerShape(TypeUI.RadiusCard),
            containerColor = palette.cardBg,
            contentPadding = PaddingValues(16.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.LibraryMusic,
                    tint = palette.accent,
                    containerColor = palette.accent.copy(alpha = 0.16f),
                    size = 40.dp,
                    iconSize = 20.dp
                )
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Музыка",
                        color = TypeUI.TextPrimary,
                        fontSize = 16.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = "Яндекс Музыка · Spotify Connect · SoundCloud · Радио · AirPlay 2",
                        color = TypeUI.TextSecondary,
                        fontSize = 12.sp
                    )
                }
                Icon(
                    imageVector = if (musicDrawerExpanded) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                    contentDescription = null,
                    tint = TypeUI.TextSecondary
                )
            }
        }

        AnimatedVisibility(visible = musicDrawerExpanded) {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {

        AtriSurfaceCard(
            shape = RoundedCornerShape(TypeUI.RadiusCard),
            containerColor = palette.cardBg,
            contentPadding = PaddingValues(16.dp)
        ) {
            Column(
                modifier = Modifier.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    AtriIconBadge(
                        icon = Icons.Rounded.MusicNote,
                        tint = Color(0xFFFFCC00),
                        containerColor = Color(0xFFFFCC00).copy(alpha = 0.16f),
                        size = 40.dp,
                        iconSize = 20.dp
                    )
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "Яндекс Музыка",
                            color = TypeUI.TextPrimary,
                            fontSize = 16.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                        Text(
                            text = if (ymStatus.loggedIn) {
                                "Активна (${ymStatus.displayName.ifBlank { ymStatus.login }}) · AtriStation видна в ЯМ"
                            } else {
                                "После входа колонка появится в приложении ЯМ"
                            },
                            color = if (ymStatus.loggedIn) TypeUI.Success else TypeUI.TextSecondary,
                            fontSize = 13.sp
                        )
                    }
                    if (!ymStatus.loggedIn) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            AtriPillButton(
                                text = "По коду",
                                accentColor = Color(0xFFFFCC00),
                                onClick = { showYmDeviceCode = true }
                            )
                            AtriPillButton(
                                text = "WebView",
                                accentColor = Color(0xFFFFCC00).copy(alpha = 0.72f),
                                onClick = {
                                    if (hasSavedYandexToken && onYandexQuickReconnect != null) {
                                        onYandexQuickReconnect()
                                    } else {
                                        showYmWebView = true
                                    }
                                }
                            )
                        }
                    }
                }

                if (ymStatus.loggedIn) {
                    Surface(
                        shape = RoundedCornerShape(16.dp),
                        color = palette.cardHighBg,
                        border = BorderStroke(1.dp, TypeUI.Hairline)
                    ) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 14.dp, vertical = 10.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text(
                                    text = "Управление из приложения Яндекс Музыка",
                                    color = TypeUI.TextPrimary,
                                    fontSize = 14.sp,
                                    fontWeight = FontWeight.Medium
                                )
                                Text(
                                    text = if (ymStatus.ynisonEnabled) "Колонка видна в списке устройств" else "Отключено — колонка скрыта в ЯМ",
                                    color = TypeUI.TextSecondary,
                                    fontSize = 12.sp
                                )
                            }
                            Spacer(Modifier.width(10.dp))
                            AtriSwitch(
                                checked = ymStatus.ynisonEnabled,
                                onCheckedChange = { onToggleYnison(it) },
                                accentColor = palette.accent
                            )
                        }
                    }
                    OutlinedButton(
                        onClick = { confirmYandexLogout = true },
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        border = BorderStroke(1.dp, TypeUI.Destructive.copy(alpha = 0.35f)),
                        modifier = Modifier.fillMaxWidth(),
                        colors = ButtonDefaults.outlinedButtonColors(contentColor = TypeUI.Destructive)
                    ) {
                        Icon(Icons.Rounded.LinkOff, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(8.dp))
                        Text("Отключить и убрать AtriStation из Яндекс Музыки")
                    }
                }
            }
        }

        // 3. Spotify Connect (OpenStation-style receiver + Web API Client ID + OAuth token)
        val spotifyConfigured = spotifyEnabled || spotifyToken.isNotBlank() || spotifyClientId.isNotBlank()
        AtriSurfaceCard(
            shape = RoundedCornerShape(TypeUI.RadiusCard),
            containerColor = palette.cardBg,
            contentPadding = PaddingValues(16.dp)
        ) {
            Column(
                modifier = Modifier.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    AtriIconBadge(
                        icon = Icons.Rounded.LibraryMusic,
                        tint = Color(0xFF1DB954),
                        containerColor = Color(0xFF1DB954).copy(alpha = 0.16f),
                        size = 40.dp,
                        iconSize = 20.dp
                    )
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "Spotify Connect",
                            color = TypeUI.TextPrimary,
                            fontSize = 16.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                        Text(
                            text = when {
                                spotifyEnabled && spotifyToken.isNotBlank() ->
                                    "Подключён · приёмник librespot (AtriStation)"
                                spotifyEnabled ->
                                    "Включён · приёмник librespot (AtriStation)"
                                spotifyToken.isNotBlank() ->
                                    "Токен сохранён · приёмник выключен"
                                spotifyClientId.isNotBlank() ->
                                    "Client ID сохранён · синхронизируется с AtriOS ID"
                                else ->
                                    "Spotify Connect (librespot) + Web API PKCE"
                            },
                            color = if (spotifyEnabled || spotifyToken.isNotBlank()) Color(0xFF1DB954) else TypeUI.TextSecondary,
                            fontSize = 13.sp
                        )
                    }
                    AtriPillButton(
                        text = if (spotifyConfigured) "Настроить" else "Подключить",
                        accentColor = Color(0xFF1DB954),
                        onClick = { showSpotifyDialog = true }
                    )
                }
            }
        }
        if (showSpotifyDialog) {
            var draftEnabled by remember(showSpotifyDialog, spotifyEnabled) { mutableStateOf(spotifyEnabled) }
            var draftClientId by remember(showSpotifyDialog, spotifyClientId) { mutableStateOf(spotifyClientId) }
            var draftToken by remember(showSpotifyDialog, spotifyToken) { mutableStateOf(spotifyToken) }
            var showToken by remember { mutableStateOf(false) }
            AlertDialog(
                onDismissRequest = { showSpotifyDialog = false },
                containerColor = Color(0xFF1A1B20),
                title = {
                    Text(
                        text = "Spotify Connect",
                        color = Color.White,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 18.sp
                    )
                },
                text = {
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Text(
                            text = "Приёмник librespot + Spotify Web API (PKCE). " +
                                "Укажите Client ID и/или OAuth токен — данные синхронизируются через AtriOS ID.",
                            color = Color.White.copy(alpha = 0.78f),
                            fontSize = 13.sp
                        )
                        OutlinedTextField(
                            value = draftClientId,
                            onValueChange = { draftClientId = it.trim() },
                            label = { Text("Spotify Client ID (опционально)") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth()
                        )
                        OutlinedTextField(
                            value = draftToken,
                            onValueChange = { draftToken = it.trim() },
                            label = { Text("Spotify OAuth токен") },
                            singleLine = true,
                            visualTransformation = if (showToken) VisualTransformation.None else PasswordVisualTransformation(),
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                            trailingIcon = {
                                IconButton(onClick = { showToken = !showToken }) {
                                    Icon(
                                        imageVector = if (showToken) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                                        contentDescription = null,
                                        tint = Color.White.copy(alpha = 0.7f)
                                    )
                                }
                            },
                            modifier = Modifier.fillMaxWidth()
                        )
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween
                        ) {
                            Text("Включить Spotify Connect", color = Color.White, fontSize = 14.sp)
                            AtriSwitch(
                                checked = draftEnabled,
                                onCheckedChange = { draftEnabled = it },
                                accentColor = Color(0xFF1DB954)
                            )
                        }
                    }
                },
                dismissButton = {
                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        if (spotifyConfigured) {
                            TextButton(onClick = {
                                showSpotifyDialog = false
                                onSpotifyLogout()
                            }) {
                                Text("Выйти", color = TypeUI.Destructive)
                            }
                        }
                        TextButton(onClick = { showSpotifyDialog = false }) {
                            Text("Отмена", color = Color.White.copy(alpha = 0.7f))
                        }
                    }
                },
                confirmButton = {
                    TextButton(onClick = {
                        showSpotifyDialog = false
                        onSaveSpotify(draftEnabled, draftClientId.trim(), draftToken.trim())
                    }) {
                        Text("Сохранить", color = Color(0xFF1DB954))
                    }
                }
            )
        }

        // SoundCloud (OAuth login token + built-in search/trends)
        val soundCloudLoggedIn = soundCloudToken.isNotBlank()
        AtriSurfaceCard(
            shape = RoundedCornerShape(TypeUI.RadiusCard),
            containerColor = palette.cardBg,
            contentPadding = PaddingValues(16.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.CloudQueue,
                    tint = Color(0xFFFF5500),
                    containerColor = Color(0xFFFF5500).copy(alpha = 0.14f),
                    size = 40.dp,
                    iconSize = 20.dp
                )
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "SoundCloud",
                        color = TypeUI.TextPrimary,
                        fontSize = 16.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = if (soundCloudLoggedIn) {
                            "Подключён · OAuth токен сохранён в AtriOS ID"
                        } else {
                            "Поиск и тренды без входа · войдите для библиотеки"
                        },
                        color = if (soundCloudLoggedIn) Color(0xFFFF5500) else TypeUI.TextSecondary,
                        fontSize = 13.sp
                    )
                }
                AtriPillButton(
                    text = if (soundCloudLoggedIn) "Настроить" else "Войти",
                    accentColor = Color(0xFFFF5500),
                    onClick = { showSoundCloudDialog = true }
                )
            }
        }
        if (showSoundCloudDialog) {
            var draftScToken by remember(showSoundCloudDialog, soundCloudToken) { mutableStateOf(soundCloudToken) }
            var showScToken by remember { mutableStateOf(false) }
            AlertDialog(
                onDismissRequest = { showSoundCloudDialog = false },
                containerColor = Color(0xFF1A1B20),
                title = {
                    Text(
                        text = "SoundCloud",
                        color = Color.White,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 18.sp
                    )
                },
                text = {
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Text(
                            text = "Поиск и тренды работают без входа. " +
                                "Укажите OAuth токен SoundCloud для доступа к лайкам и плейлистам — " +
                                "он автоматически синхронизируется через AtriOS ID.",
                            color = Color.White.copy(alpha = 0.78f),
                            fontSize = 13.sp
                        )
                        OutlinedTextField(
                            value = draftScToken,
                            onValueChange = { draftScToken = it.trim() },
                            label = { Text("SoundCloud OAuth токен") },
                            singleLine = true,
                            visualTransformation = if (showScToken) VisualTransformation.None else PasswordVisualTransformation(),
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                            trailingIcon = {
                                IconButton(onClick = { showScToken = !showScToken }) {
                                    Icon(
                                        imageVector = if (showScToken) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                                        contentDescription = null,
                                        tint = Color.White.copy(alpha = 0.7f)
                                    )
                                }
                            },
                            modifier = Modifier.fillMaxWidth()
                        )
                    }
                },
                dismissButton = {
                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        if (soundCloudLoggedIn) {
                            TextButton(onClick = {
                                showSoundCloudDialog = false
                                onSoundCloudLogout()
                            }) {
                                Text("Выйти", color = TypeUI.Destructive)
                            }
                        }
                        TextButton(onClick = { showSoundCloudDialog = false }) {
                            Text("Отмена", color = Color.White.copy(alpha = 0.7f))
                        }
                    }
                },
                confirmButton = {
                    TextButton(onClick = {
                        showSoundCloudDialog = false
                        onSaveSoundCloud(draftScToken.trim())
                    }) {
                        Text("Сохранить", color = Color(0xFFFF5500))
                    }
                }
            )
        }

        // Internet Radio (24 presets)
        AtriSurfaceCard(
            shape = RoundedCornerShape(TypeUI.RadiusCard),
            containerColor = palette.cardBg,
            contentPadding = PaddingValues(16.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.Radio,
                    tint = Color(0xFF4DA3FF),
                    containerColor = Color(0xFF4DA3FF).copy(alpha = 0.14f),
                    size = 40.dp,
                    iconSize = 20.dp
                )
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Интернет-радио",
                        color = TypeUI.TextPrimary,
                        fontSize = 16.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = "Скажите: «Атри, включи интернет-радио Европа Плюс» " +
                            "(24 станции: Европа Плюс, Record, DFM, Наше, Relax FM, Lofi и др.)",
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp
                    )
                }
                Surface(
                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                    color = TypeUI.Success.copy(alpha = 0.16f)
                ) {
                    Text(
                        text = "24 станции",
                        color = TypeUI.Success,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp)
                    )
                }
            }
        }

        // AirPlay 2 receiver
        AtriSurfaceCard(
            shape = RoundedCornerShape(TypeUI.RadiusCard),
            containerColor = palette.cardBg,
            contentPadding = PaddingValues(16.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.Cast,
                    tint = TypeUI.TextSecondary,
                    size = 40.dp,
                    iconSize = 20.dp
                )
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "AirPlay 2",
                        color = TypeUI.TextPrimary,
                        fontSize = 16.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = "Приёмник с iPhone/Mac (вкл/выкл скоро в настройках колонки)",
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp
                    )
                }
                Surface(
                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                    color = TypeUI.Hairline
                ) {
                    Text(
                        text = "Скоро",
                        color = TypeUI.TextSecondary,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp)
                    )
                }
            }
        }
            }
        }

        // Collapsible Atri Command section (collapsed by default)
        AtriSurfaceCard(
            modifier = Modifier.clickable { atriCommandExpanded = !atriCommandExpanded },
            shape = RoundedCornerShape(TypeUI.RadiusCard),
            containerColor = palette.cardBg,
            contentPadding = PaddingValues(16.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.Terminal,
                    tint = palette.accent,
                    containerColor = palette.accent.copy(alpha = 0.16f),
                    size = 40.dp,
                    iconSize = 20.dp
                )
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Атри Команд",
                        color = TypeUI.TextPrimary,
                        fontSize = 16.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = "Atri Command · голосовые сценарии и команды",
                        color = TypeUI.TextSecondary,
                        fontSize = 12.sp
                    )
                }
                Icon(
                    imageVector = if (atriCommandExpanded) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                    contentDescription = null,
                    tint = TypeUI.TextSecondary
                )
            }
        }

        AnimatedVisibility(visible = atriCommandExpanded) {
            AtriSurfaceCard(
                shape = RoundedCornerShape(TypeUI.RadiusCard),
                containerColor = palette.cardBg,
                contentPadding = PaddingValues(16.dp)
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        text = "Быстрые голосовые команды",
                        color = TypeUI.TextPrimary,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = "• «Атри, включи интернет-радио Европа Плюс»\n" +
                            "• «Атри, пауза» / «Атри, продолжить»\n" +
                            "• «Атри, громкость сорок» / «Атри, громче на 15»",
                        color = TypeUI.TextSecondary,
                        fontSize = 13.sp,
                        lineHeight = 19.sp
                    )
                }
            }
        }

        // Collapsible Smart Home (Zigbee <-> Home Assistant + Offline/Online Scenarios)
        AtriSurfaceCard(
            modifier = Modifier
                .fillMaxWidth()
                .clickable { smartHomeExpanded = !smartHomeExpanded },
            shape = RoundedCornerShape(TypeUI.RadiusCard),
            containerColor = palette.cardBg,
            contentPadding = PaddingValues(16.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Умный дом · Zigbee ↔ HA",
                        color = TypeUI.TextPrimary,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = "Telink NCP · двусторонняя синхронизация · сценарии",
                        color = TypeUI.TextSecondary,
                        fontSize = 12.sp
                    )
                }
                Text(
                    text = if (smartHomeExpanded) "Скрыть" else "Открыть",
                    color = Color(0xFF3B82F6),
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium
                )
            }
        }
        AnimatedVisibility(visible = smartHomeExpanded) {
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
        }

        // Collapsible Gemini Live API configuration
        AtriSurfaceCard(
            modifier = Modifier
                .fillMaxWidth()
                .clickable { geminiExpanded = !geminiExpanded },
            shape = RoundedCornerShape(TypeUI.RadiusCard),
            containerColor = palette.cardBg,
            contentPadding = PaddingValues(16.dp)
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Gemini Live API",
                        color = TypeUI.TextPrimary,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = if (geminiEnabled && geminiApiKey.isNotBlank()) "Включён · native audio 24 кГц" else "WebSocket · Aoede · живой диалог",
                        color = TypeUI.TextSecondary,
                        fontSize = 12.sp
                    )
                }
                Text(
                    text = if (geminiExpanded) "Скрыть" else "Настроить",
                    color = Color(0xFF3B82F6),
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium
                )
            }
        }
        AnimatedVisibility(visible = geminiExpanded) {
            AtriSurfaceCard(
                shape = RoundedCornerShape(TypeUI.RadiusCard),
                containerColor = palette.cardBg,
                contentPadding = PaddingValues(16.dp)
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    OutlinedTextField(
                        value = geminiApiKey,
                        onValueChange = { geminiApiKey = it },
                        label = { Text("Gemini API Key (AI Studio)") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth()
                    )
                    Text(
                        text = "Модель: gemini-2.5-flash-native-audio-preview-09-2025 · голос Aoede",
                        color = TypeUI.TextSecondary,
                        fontSize = 12.sp
                    )
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Text("Включить Gemini Live", color = TypeUI.TextPrimary, fontSize = 14.sp)
                        Switch(checked = geminiEnabled, onCheckedChange = { geminiEnabled = it })
                    }
                }
            }
        }

        Spacer(Modifier.height(12.dp))
        SkillsAndRelationsSection()
        Spacer(Modifier.height(16.dp))
    }

    if (showYmWebView) {
        YandexOAuthDialog(
            onToken = { tok ->
                showYmWebView = false
                onYandexLoginToken(tok)
            },
            onDismiss = { showYmWebView = false }
        )
    }

    if (showYmDeviceCode) {
        YandexDeviceCodeDialog(
            onToken = { tok ->
                showYmDeviceCode = false
                onYandexLoginToken(tok)
            },
            onDismiss = { showYmDeviceCode = false }
        )
    }

    if (confirmAccountLogout) {
        ConfirmDestructiveDialog(
            title = "Выйти из аккаунта?",
            message = "Будут очищены данные аккаунта на этом устройстве.",
            confirmText = "Выйти",
            onConfirm = {
                confirmAccountLogout = false
                onAccountLogout()
            },
            onDismiss = { confirmAccountLogout = false }
        )
    }

    if (confirmYandexLogout) {
        ConfirmDestructiveDialog(
            title = "Отключить Яндекс Музыку?",
            message = "Сохранённый токен Яндекс Музыки будет удалён.",
            confirmText = "Отключить",
            onConfirm = {
                confirmYandexLogout = false
                onYandexLogout()
            },
            onDismiss = { confirmYandexLogout = false }
        )
    }
}

@SuppressLint("SetJavaScriptEnabled")
@Composable
private fun YandexOAuthDialog(
    onToken: (String) -> Unit,
    onDismiss: () -> Unit
) {
    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false)
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .background(MaterialTheme.colorScheme.background)
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(MaterialTheme.colorScheme.surfaceVariant)
                    .padding(horizontal = 14.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween
            ) {
                Text("Вход в Яндекс Музыку", color = TypeUI.TextPrimary, fontWeight = FontWeight.SemiBold, fontSize = 16.sp)
                IconButton(onClick = onDismiss) {
                    Icon(Icons.Rounded.Close, contentDescription = "Закрыть", tint = TypeUI.TextPrimary)
                }
            }
            var webViewRef by remember { mutableStateOf<WebView?>(null) }
            DisposableEffect(Unit) {
                onDispose { webViewRef?.destroy() }
            }
            AndroidView(
                modifier = Modifier.fillMaxSize(),
                factory = { ctx ->
                    WebView(ctx).apply {
                        webViewRef = this
                        setBackgroundColor(android.graphics.Color.parseColor("#13141A"))
                        settings.javaScriptEnabled = true
                        settings.domStorageEnabled = true
                        webViewClient = object : WebViewClient() {
                            private var handled = false
                            private fun checkUrl(u: String?): Boolean {
                                if (handled || u.isNullOrBlank() || !u.contains("access_token=")) return false
                                val tok = YMusicStatus.extractAccessToken(u)
                                if (tok.isNotBlank() && !tok.startsWith("http")) {
                                    handled = true
                                    onToken(tok)
                                    return true
                                }
                                return false
                            }
                            override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean {
                                return checkUrl(request?.url?.toString())
                            }
                            override fun onPageFinished(view: WebView?, url: String?) {
                                checkUrl(url)
                            }
                        }
                        loadUrl(YMusicStatus.OAUTH_URL)
                    }
                }
            )
        }
    }
}

@Composable
private fun YandexDeviceCodeDialog(
    onToken: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val context = androidx.compose.ui.platform.LocalContext.current
    var session by remember { mutableStateOf<YandexDeviceAuthClient.Session?>(null) }
    var errorText by remember { mutableStateOf<String?>(null) }
    var statusText by remember { mutableStateOf("Получаем код у Яндекса...") }

    LaunchedEffect(Unit) {
        val req = withContext(Dispatchers.IO) { YandexDeviceAuthClient.requestDeviceCode() }
        req.onFailure {
            errorText = it.message ?: "Не удалось получить код"
            return@LaunchedEffect
        }
        val s = req.getOrThrow()
        session = s
        statusText = "Откройте ya.ru/device и введите код"
        var intervalMs = s.intervalSecs * 1000L
        val deadline = System.currentTimeMillis() + s.expiresInSecs * 1000L
        while (System.currentTimeMillis() < deadline) {
            delay(intervalMs)
            when (val res = withContext(Dispatchers.IO) { YandexDeviceAuthClient.pollToken(s.deviceCode) }) {
                is YandexDeviceAuthClient.PollResult.Authorized -> {
                    onToken(res.accessToken)
                    return@LaunchedEffect
                }
                is YandexDeviceAuthClient.PollResult.Pending -> Unit
                is YandexDeviceAuthClient.PollResult.SlowDown -> intervalMs += 2000L
                is YandexDeviceAuthClient.PollResult.Expired -> {
                    errorText = res.message
                    return@LaunchedEffect
                }
                is YandexDeviceAuthClient.PollResult.Error -> {
                    errorText = res.message
                    return@LaunchedEffect
                }
            }
        }
        errorText = "Время ожидания истекло"
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = Color(0xFF1A1B20),
        title = {
            Text(
                text = "Вход в Яндекс Музыку",
                color = Color.White,
                fontWeight = FontWeight.SemiBold,
                fontSize = 18.sp
            )
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(
                    text = errorText ?: statusText,
                    color = if (errorText != null) Color(0xFFFF6B6B) else Color.White.copy(alpha = 0.78f),
                    fontSize = 14.sp
                )
                session?.let { s ->
                    Surface(
                        shape = RoundedCornerShape(14.dp),
                        color = Color(0xFFFFCC00).copy(alpha = 0.14f)
                    ) {
                        Text(
                            text = s.userCode,
                            color = Color(0xFFFFCC00),
                            fontSize = 26.sp,
                            fontWeight = FontWeight.Bold,
                            letterSpacing = 2.sp,
                            modifier = Modifier.padding(horizontal = 18.dp, vertical = 10.dp)
                        )
                    }
                    AtriPillButton(
                        text = "Открыть ya.ru/device",
                        accentColor = Color(0xFFFFCC00),
                        onClick = {
                            runCatching {
                                context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(s.verificationUrl)))
                            }
                        }
                    )
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) {
                Text("Закрыть", color = Color.White.copy(alpha = 0.8f))
            }
        }
    )
}
