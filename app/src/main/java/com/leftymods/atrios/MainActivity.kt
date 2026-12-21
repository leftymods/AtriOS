package com.leftymods.atrios

import android.Manifest
import android.accounts.AccountManager
import android.annotation.SuppressLint
import android.app.Activity
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothManager
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import com.leftymods.atrios.ui.atriExpandIn
import com.leftymods.atrios.ui.atriExpandOut
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.expandVertically
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.togetherWith
import androidx.compose.animation.slideOutHorizontally
import com.leftymods.atrios.ui.theme.TypeUI
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.core.tween
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.scaleOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.leftymods.atrios.data.RelayConfig
import com.leftymods.atrios.data.SpeakerStorage
import com.leftymods.atrios.model.AlarmItem
import com.leftymods.atrios.model.SavedSpeaker
import com.leftymods.atrios.model.SpeakerStatus
import com.leftymods.atrios.model.TimerItem
import com.leftymods.atrios.model.YMusicAlbum
import com.leftymods.atrios.model.YMusicCollection
import com.leftymods.atrios.model.YMusicOrb
import com.leftymods.atrios.model.YMusicTrack
import com.leftymods.atrios.model.AtriPluginInfo
import com.leftymods.atrios.model.PluginSettingInfo
import com.leftymods.atrios.ui.MusicQualityCard
import com.leftymods.atrios.ui.RoomCard
import com.leftymods.atrios.ui.SkillsAndRelationsSection
import com.leftymods.atrios.ui.WeatherCard
import com.leftymods.atrios.ui.AddSpeakerSheet
import com.leftymods.atrios.ui.AppUpdateCard
import com.leftymods.atrios.ui.AsyncCoverArt
import com.leftymods.atrios.ui.AtriActionBannerCard
import com.leftymods.atrios.ui.AtriHomeHubScreen
import com.leftymods.atrios.ui.AtriHomeScreen
import com.leftymods.atrios.ui.AtriIconBadge
import com.leftymods.atrios.ui.AtriPillButton
import com.leftymods.atrios.ui.AtriSectionTitle
import com.leftymods.atrios.ui.AtriSettingsRow
import com.leftymods.atrios.ui.AtriSheetHeader
import com.leftymods.atrios.ui.atriSharedAxisX
import com.leftymods.atrios.ui.rememberReducedMotion
import com.leftymods.atrios.ui.AtriSurfaceCard
import com.leftymods.atrios.ui.AtriSwitch
import com.leftymods.atrios.ui.AudioCard
import com.leftymods.atrios.ui.EqualizerPanel
import com.leftymods.atrios.ui.FirmwareOtaCard
import com.leftymods.atrios.ui.IntegrationsScreen
import com.leftymods.atrios.ui.BluetoothCard
import com.leftymods.atrios.ui.DevicePickerSection
import com.leftymods.atrios.ui.LedAndScreenCard
import com.leftymods.atrios.ui.TelemetryCard
import com.leftymods.atrios.ui.TimeAndTimezoneCard
import com.leftymods.atrios.ui.TimersAndAlarmsCard
import com.leftymods.atrios.ui.WifiCard
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import com.leftymods.atrios.ui.theme.AppPalette
import com.leftymods.atrios.ui.theme.AtriOSTheme
import com.leftymods.atrios.ui.theme.SurfaceMode
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        applyFullScreenImmersive()
        setContent {
            AtriOSRoot()
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) applyFullScreenImmersive()
    }

    private fun applyFullScreenImmersive() {
        WindowCompat.setDecorFitsSystemWindows(window, false)
        val ctrl = WindowInsetsControllerCompat(window, window.decorView)
        ctrl.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        ctrl.hide(WindowInsetsCompat.Type.navigationBars())
    }
}

private enum class AppTab(val label: String, val icon: ImageVector) {
    HOME("Мой дом", Icons.Rounded.Home),
    INTEGRATIONS("Сервисы", Icons.Rounded.Extension),
    SETTINGS("Настройки", Icons.Rounded.Tune)
}

private enum class SpeakerTab(val label: String, val icon: ImageVector) {
    CONTROL("Управление", Icons.Rounded.GraphicEq),
    TIMERS("Таймеры", Icons.Rounded.Timer),
    SETTINGS("Настройки", Icons.Rounded.Tune)
}

private enum class SpeakerSettingsPage(val title: String, val subtitle: String, val icon: ImageVector) {
    ROOT("Управление станцией", "", Icons.Rounded.Tune),
    NETWORK("Сеть и Bluetooth", "Wi-Fi, видимость и сопряжение", Icons.Rounded.Wifi),
    INTEGRATIONS("Интеграции и сервисы", "Яндекс Музыка, Spotify, AtriOS ID", Icons.Rounded.Extension),
    SOUND("Звук и эквалайзер", "Громкость, эквалайзер, качество", Icons.Rounded.GraphicEq),
    QUALITY("Качество музыки", "Поток Яндекс Музыки для следующих треков", Icons.Rounded.MusicNote),
    LIGHTING("Экран и кольцо", "Индикация на колонке", Icons.Rounded.LightMode),
    PLUGINS("Ассистент и плагины", "Слово активации и настройки служб", Icons.Rounded.AutoAwesome),
    ROOM("Комната и имя", "Расположение колонки в доме", Icons.Rounded.Home),
    TIME("Регион, время и погода", "Часовой пояс, NTP и город погоды", Icons.Rounded.Schedule),
    FIRMWARE_OTA("Обновление прошивки (OTA)", "Прошивка колонки", Icons.Rounded.SystemUpdate),
    ABOUT("Об устройстве", "Модель, ревизия, прошивка", Icons.Rounded.Info),
    DEBUG("Диагностика", "Логи, VQE, Relay, терминал, тест звука", Icons.Rounded.BugReport);

    val parent: SpeakerSettingsPage?
        get() = when (this) {
            ROOT -> null
            QUALITY -> SOUND
            DEBUG -> ABOUT
            else -> ROOT
        }
}

private enum class AppSettingsPage(val title: String, val subtitle: String, val icon: ImageVector) {
    ROOT("Настройки приложения", "", Icons.Rounded.Tune),
    PALETTE("Оформление и палитра", "Режим (тёмный / светлый / OLED) и цвета", Icons.Rounded.Palette),
    APP_UPDATES("Обновление приложения", "Проверка и установка APK", Icons.Rounded.InstallMobile),
    APP_ABOUT("О приложении", "Версия и информация о клиенте", Icons.Rounded.Info)
}

@Composable
private fun AtriPluginSetting(
    plugin: AtriPluginInfo,
    setting: PluginSettingInfo,
    enabled: Boolean,
    accentColor: Color,
    onChange: (String) -> Unit
) {
    val stored = plugin.settings[setting.key]
    val effective = stored ?: setting.defaultValue
    when (setting.kind) {
        "boolean" -> {
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Column(Modifier.weight(1f).padding(end = 12.dp)) {
                    Text(setting.label, color = TypeUI.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium)
                    if (setting.description.isNotBlank()) Text(setting.description, color = TypeUI.TextSecondary, fontSize = 12.sp, lineHeight = 16.sp)
                }
                AtriSwitch(
                    checked = effective == "true",
                    onCheckedChange = { onChange(it.toString()) },
                    enabled = enabled,
                    accentColor = accentColor
                )
            }
        }
        "integer" -> {
            val min = (setting.min ?: 0).toFloat()
            val max = (setting.max ?: 100).toFloat().coerceAtLeast(min + 1f)
            var sliderValue by remember(plugin.id, setting.key, effective) {
                mutableStateOf((effective.toFloatOrNull() ?: min).coerceIn(min, max))
            }
            val unitSuffix = if (setting.key.contains("threshold") || setting.label.contains("%")) "%" else ""
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(setting.label, color = TypeUI.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium, modifier = Modifier.weight(1f))
                    Surface(
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        color = accentColor.copy(alpha = 0.16f)
                    ) {
                        Text(
                            text = "${sliderValue.toInt()}$unitSuffix",
                            color = accentColor,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.padding(horizontal = 10.dp, vertical = 3.dp)
                        )
                    }
                }
                if (setting.description.isNotBlank()) Text(setting.description, color = TypeUI.TextSecondary, fontSize = 12.sp, lineHeight = 16.sp)
                Slider(
                    value = sliderValue,
                    onValueChange = { sliderValue = it },
                    onValueChangeFinished = { onChange(sliderValue.toInt().toString()) },
                    valueRange = min..max,
                    enabled = enabled,
                    colors = SliderDefaults.colors(
                        thumbColor = accentColor,
                        activeTrackColor = accentColor,
                        inactiveTrackColor = TypeUI.SwitchTrackOff
                    )
                )
            }
        }
        "choice" -> {
            var expanded by remember(plugin.id, setting.key) { mutableStateOf(false) }
            val selected = setting.choices.firstOrNull { it.value == effective }?.label ?: effective
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(setting.label, color = TypeUI.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.Medium)
                if (setting.description.isNotBlank()) Text(setting.description, color = TypeUI.TextSecondary, fontSize = 12.sp, lineHeight = 16.sp)
                Box(modifier = Modifier.fillMaxWidth()) {
                    Surface(
                        onClick = { if (enabled) expanded = true },
                        enabled = enabled,
                        shape = RoundedCornerShape(14.dp),
                        color = TypeUI.SurfaceElevated.copy(alpha = if (enabled) 0.55f else 0.25f),
                        border = BorderStroke(1.dp, TypeUI.Hairline),
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Row(
                            modifier = Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.SpaceBetween
                        ) {
                            Text(
                                text = selected,
                                color = if (enabled) TypeUI.TextPrimary else TypeUI.TextSecondary,
                                fontSize = 14.sp,
                                fontWeight = FontWeight.Medium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f)
                            )
                            Icon(
                                imageVector = Icons.Rounded.KeyboardArrowDown,
                                contentDescription = null,
                                tint = TypeUI.TextSecondary,
                                modifier = Modifier.size(20.dp)
                            )
                        }
                    }
                    DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
                        setting.choices.forEach { choice ->
                            val isSelected = choice.value == effective
                            DropdownMenuItem(
                                text = {
                                    Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                                    ) {
                                        Text(
                                            choice.label,
                                            color = if (isSelected) accentColor else TypeUI.TextPrimary,
                                            fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Normal
                                        )
                                        if (isSelected) {
                                            Icon(
                                                Icons.Rounded.Check,
                                                contentDescription = null,
                                                tint = accentColor,
                                                modifier = Modifier.size(16.dp)
                                            )
                                        }
                                    }
                                },
                                onClick = { expanded = false; onChange(choice.value) }
                            )
                        }
                    }
                }
            }
        }
        else -> {
            val shownValue = if (setting.secret) "" else effective
            var draft by remember(plugin.id, setting.key, shownValue) { mutableStateOf(shownValue) }
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                OutlinedTextField(
                    value = draft,
                    onValueChange = { draft = it.take(setting.maxLength ?: 256) },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text(setting.label) },
                    supportingText = {
                        when {
                            setting.secret && !effective.isNullOrBlank() -> Text("Секрет сохранён на колонке. Поле оставлено пустым.")
                            setting.description.isNotBlank() -> Text(setting.description)
                        }
                    },
                    singleLine = true,
                    visualTransformation = if (setting.secret) PasswordVisualTransformation() else androidx.compose.ui.text.input.VisualTransformation.None,
                    enabled = enabled,
                    shape = RoundedCornerShape(14.dp)
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(
                        onClick = { onChange(draft); draft = "" },
                        enabled = enabled && draft.isNotBlank()
                    ) { Text("Сохранить") }
                    if (setting.secret && !effective.isNullOrBlank()) {
                        TextButton(onClick = { onChange(""); draft = "" }, enabled = enabled) { Text("Очистить") }
                    }
                }
            }
        }
    }
}

@Composable
fun AtriOSRoot() {
    val context = LocalContext.current
    val storage = remember { SpeakerStorage(context) }
    val initCustom = remember { storage.loadCustomColors() }
    var palette by remember {
        mutableStateOf(AppPalette.fromId(storage.loadPaletteId(), initCustom.first, initCustom.second))
    }
    var surfaceMode by remember {
        mutableStateOf(SurfaceMode.fromId(storage.loadSurfaceMode()))
    }
    val effectivePalette = remember(palette, surfaceMode) {
        palette.withSurfaceMode(surfaceMode)
    }

    AtriOSTheme(palette = effectivePalette, surfaceMode = surfaceMode) {
        AtriOSApp(
            storage = storage,
            palette = effectivePalette,
            surfaceMode = surfaceMode,
            onPaletteChange = { p ->
                palette = p
                storage.savePaletteId(p.id)
                if (p.id == "custom") {
                    storage.saveCustomColors(p.accent.toArgb(), p.aura2.toArgb())
                }
            },
            onSurfaceModeChange = { mode ->
                surfaceMode = mode
                storage.saveSurfaceMode(mode.id)
            }
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@SuppressLint("MissingPermission")
@Composable
fun AtriOSApp(
    storage: SpeakerStorage,
    palette: AppPalette,
    surfaceMode: SurfaceMode,
    onPaletteChange: (AppPalette) -> Unit,
    onSurfaceModeChange: (SurfaceMode) -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val snackbarHostState = remember { SnackbarHostState() }
    val reducedMotion = rememberReducedMotion()
    var connected by remember { mutableStateOf(false) }
    var activeDevice by remember { mutableStateOf<BluetoothDevice?>(null) }
    var connText by remember { mutableStateOf("Ищем колонку…") }
    var autoConnectState by remember { mutableStateOf("trying") }
    var autoAttemptSeq by remember { mutableIntStateOf(0) }
    var lastBtAutoAttemptMs by remember { mutableStateOf(0L) }
    val showOfflineSnackbar: () -> Unit = {
        scope.launch {
            snackbarHostState.currentSnackbarData?.dismiss()
            val msg = if (!connected && autoConnectState == "trying") {
                "Подключение к колонке…"
            } else {
                "Колонка не в сети"
            }
            snackbarHostState.showSnackbar(msg)
        }
    }
    val btManager = remember { context.getSystemService(BluetoothManager::class.java) }
    val adapter: BluetoothAdapter? = btManager?.adapter

    var hasPerms by remember {
        mutableStateOf(
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                ContextCompat.checkSelfPermission(context, Manifest.permission.BLUETOOTH_CONNECT) ==
                    PackageManager.PERMISSION_GRANTED &&
                    ContextCompat.checkSelfPermission(context, Manifest.permission.BLUETOOTH_SCAN) ==
                    PackageManager.PERMISSION_GRANTED
            } else {
                ContextCompat.checkSelfPermission(context, Manifest.permission.ACCESS_FINE_LOCATION) ==
                    PackageManager.PERMISSION_GRANTED
            }
        )
    }
    val permLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions()
    ) { res -> hasPerms = res.values.all { it } }

    var status by remember { mutableStateOf(SpeakerStatus()) }
    var sliderVol by remember { mutableFloatStateOf(60f) }
    var weatherForecast by remember { mutableStateOf("") }
    var timers by remember { mutableStateOf<List<TimerItem>>(emptyList()) }
    var alarms by remember { mutableStateOf<List<AlarmItem>>(emptyList()) }
    var alarmSound by remember { mutableStateOf("sunrise_chimes") }
    var timerSound by remember { mutableStateOf("crystal_pulse") }
    var alertSounds by remember {
        mutableStateOf(
            listOf(
                "sunrise_chimes" to "Sunrise Chimes",
                "atri_aurora" to "Atri Aurora",
                "gentle_marimba" to "Gentle Marimba",
                "crystal_pulse" to "Crystal Pulse",
                "morning_bells" to "Morning Bells",
            )
        )
    }
    var ymSearchResults by remember { mutableStateOf<List<YMusicTrack>>(emptyList()) }
    var ymAlbumResults by remember { mutableStateOf<List<YMusicAlbum>>(emptyList()) }
    var ymOrbs by remember { mutableStateOf<List<YMusicOrb>>(emptyList()) }
    var ymCollection by remember { mutableStateOf(YMusicCollection()) }
    var termE2eeReady by remember { mutableStateOf(false) }
    var termE2eeStatus by remember { mutableStateOf("E2EE не подключён (X25519 + ChaCha20)") }
    var termOutputLog by remember { mutableStateOf("") }
    var termCmdInput by remember { mutableStateOf("") }
    var savedSpeakers by remember { mutableStateOf(storage.loadSpeakers()) }
    var relayConfig by remember { mutableStateOf(storage.loadRelayConfig()) }

    val accountClient = remember { AtriAccountClient(context) }
    var accountState by remember { mutableStateOf(accountClient.loadCachedState()) }
    var accountBusy by remember { mutableStateOf(false) }
    var accountError by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(Unit) {
        if (accountState.loggedIn) {
            withContext(Dispatchers.IO) { accountClient.syncVault() }
                .onSuccess { accountState = it }
        }
    }

    var selectedTab by rememberSaveable { mutableStateOf(AppTab.HOME) }
    var openedSpeakerMac by rememberSaveable { mutableStateOf<String?>(null) }
    var speakerTab by rememberSaveable { mutableStateOf(SpeakerTab.CONTROL) }
    var speakerSettingsPage by rememberSaveable { mutableStateOf(SpeakerSettingsPage.ROOT) }
    var appSettingsPage by rememberSaveable { mutableStateOf(AppSettingsPage.ROOT) }
    var showAddSpeakerSheet by rememberSaveable { mutableStateOf(false) }
    var connectingMac by remember { mutableStateOf<String?>(null) }
    var bondedRefreshSeq by remember { mutableIntStateOf(0) }
    var atriPluginSupport by remember { mutableStateOf(false) }
    var atriPlugins by remember { mutableStateOf<List<AtriPluginInfo>>(emptyList()) }
    val lastUserActionRef = remember { java.util.concurrent.atomic.AtomicLong(0L) }
    val rejectedOldTitleRef = remember { java.util.concurrent.atomic.AtomicReference<String?>(null) }
    val rejectedOldTrackIdRef = remember { java.util.concurrent.atomic.AtomicReference<String?>(null) }
    val rejectedUntilRef = remember { java.util.concurrent.atomic.AtomicLong(0L) }
    val pendingPlayStateRef = remember { java.util.concurrent.atomic.AtomicReference<String?>(null) }
    val pendingPlayStateUntilRef = remember { java.util.concurrent.atomic.AtomicLong(0L) }
    val lastYmSeqRef = remember { java.util.concurrent.atomic.AtomicLong(0L) }
    val ymExplicitLogoutRef = remember { java.util.concurrent.atomic.AtomicBoolean(false) }
    val pendingVolRef = remember { java.util.concurrent.atomic.AtomicInteger(-1) }
    val pendingVolUntilRef = remember { java.util.concurrent.atomic.AtomicLong(0L) }
    val latestSliderPctRef = remember { java.util.concurrent.atomic.AtomicInteger(60) }
    val pendingEqUntilRef = remember { java.util.concurrent.atomic.AtomicLong(0L) }
    val lastVolumeDragRef = remember { java.util.concurrent.atomic.AtomicLong(0L) }
    val lastVolumeSentRef = remember { java.util.concurrent.atomic.AtomicLong(0L) }
    val lastVolumeSentPctRef = remember { java.util.concurrent.atomic.AtomicInteger(-1) }
    val lastNextSkipMsRef = remember { java.util.concurrent.atomic.AtomicLong(0L) }
    val trackTransitionJobRef = remember { java.util.concurrent.atomic.AtomicReference<Job?>(null) }
    val lastSavedSpeakerKeyRef = remember { java.util.concurrent.atomic.AtomicReference<String>("") }
    var isTrackTransitioning by remember { mutableStateOf(false) }
    var showVolumeSheet by rememberSaveable { mutableStateOf(false) }
    var showEqSheet by rememberSaveable { mutableStateOf(false) }
    var pendingSeek by remember { mutableStateOf<PendingMusicSeek?>(null) }
    var playbackClock by remember { mutableStateOf(PlaybackClock(status.ymusic, android.os.SystemClock.elapsedRealtime())) }
    var liveElapsedMs by remember { mutableLongStateOf(0L) }
    LaunchedEffect(status.ymusic) {
        val music = status.ymusic
        playbackClock = playbackClock.sync(music, android.os.SystemClock.elapsedRealtime())
        val requested = pendingSeek ?: return@LaunchedEffect
        when (requested.outcome(music)) {
            SeekOutcome.WAITING -> Unit
            SeekOutcome.APPLIED, SeekOutcome.REPLACED -> pendingSeek = null
            SeekOutcome.FAILED -> {
                pendingSeek = null
                snackbarHostState.showSnackbar("Не удалось перемотать трек")
            }
        }
    }
    LaunchedEffect(playbackClock, selectedTab) {
        liveElapsedMs = playbackClock.positionAt(android.os.SystemClock.elapsedRealtime())
        if (selectedTab == AppTab.HOME && playbackClock.music.state == "playing") {
            while (true) {
                delay(250)
                liveElapsedMs = playbackClock.positionAt(android.os.SystemClock.elapsedRealtime())
            }
        }
    }
    var checkingAppUpdate by remember { mutableStateOf(false) }
    var appUpdateStatusMsg by remember { mutableStateOf<String?>(null) }
    var showRebootDialog by remember { mutableStateOf(false) }
    var availableAppUpdate by remember { mutableStateOf<AppReleaseInfo?>(null) }
    var appUpdateProgress by remember { mutableStateOf<Float?>(null) }

    LaunchedEffect(Unit) {
        while (true) {
            val rel = AppUpdater.checkForUpdate(context)
            if (rel != null) {
                availableAppUpdate = rel
                DebugLogStore.log("INFO", "UPDATER", "Найдена новая версия v${rel.version} — автозагрузка APK...")
                val dl = AppUpdater.downloadOnly(context, rel) { p -> appUpdateProgress = p }
                appUpdateProgress = null
                dl.onSuccess { apkFile ->
                    DebugLogStore.log("OK", "UPDATER", "APK v${rel.version} скачан (${apkFile.length() / 1024} КБ) — запуск установки")
                    AppUpdater.installApk(context, apkFile)
                }.onFailure { err ->
                    DebugLogStore.log("WARN", "UPDATER", "Ошибка автозагрузки v${rel.version}: ${err.message}")
                }
            }
            delay(30L * 60L * 1000L)
        }
    }

    val client = remember {
        BtControlClient(
            scope = scope,
            onStatus = { s ->
                val nowMs = System.currentTimeMillis()
                val staleSeq = s.ymusic.seq > 0L && s.ymusic.seq < lastYmSeqRef.get()
                val lockedYm = nowMs - lastUserActionRef.get() < 1800L
                val rejectedOld = nowMs < rejectedUntilRef.get() && (
                    (s.ymusic.title.isNotBlank() && s.ymusic.title == rejectedOldTitleRef.get()) ||
                    (s.ymusic.trackId.isNotBlank() && s.ymusic.trackId == rejectedOldTrackIdRef.get())
                )
                val wantVol = pendingVolRef.get()
                val volEchoStale = wantVol >= 0 && nowMs < pendingVolUntilRef.get() && s.volume != wantVol
                if (wantVol >= 0 && s.volume == wantVol) pendingVolRef.set(-1)
                val lockedVol = (nowMs - lastVolumeDragRef.get() < 1200L) || volEchoStale
                val lockedEq = nowMs < pendingEqUntilRef.get()
                val incomingTrackReady = isTrackTransitioning && !staleSeq && !rejectedOld &&
                    s.ymusic.trackId.isNotBlank() && !s.ymusic.trackId.startsWith("opt_") && s.ymusic.state != "loading"
                val externalYnisonUpdate = s.ymusic.mode == "ynison" && !staleSeq && (
                    s.ymusic.trackId != status.ymusic.trackId ||
                        s.ymusic.title != status.ymusic.title ||
                        s.ymusic.state != status.ymusic.state
                    )
                val emptyYmSnapshot = !s.ymusic.loggedIn && s.ymusic.seq == 0L && s.ymusic.login.isBlank() && s.ymusic.title.isBlank()
                val preserveLoggedIn = emptyYmSnapshot && status.ymusic.loggedIn && !ymExplicitLogoutRef.get()
                val nextYm = if (preserveLoggedIn || staleSeq || (!externalYnisonUpdate && (rejectedOld || (lockedYm && !incomingTrackReady)))) {
                    status.ymusic
                } else {
                    if (s.ymusic.seq > lastYmSeqRef.get()) lastYmSeqRef.set(s.ymusic.seq)
                    if (incomingTrackReady || externalYnisonUpdate) isTrackTransitioning = false
                    val wantState = pendingPlayStateRef.get()
                    if (wantState != null && nowMs < pendingPlayStateUntilRef.get() && s.ymusic.state != wantState) {
                        s.ymusic.copy(state = wantState)
                    } else {
                        if (wantState != null && s.ymusic.state == wantState) pendingPlayStateRef.set(null)
                        s.ymusic
                    }
                }
                val nextEq = if (lockedEq) status.eq else s.eq
                status = if (lockedVol) {
                    val curPct = sliderVol.roundToInt()
                    s.copy(ymusic = nextYm, eq = nextEq, volume = curPct, mute = curPct == 0)
                } else {
                    sliderVol = s.volume.toFloat()
                    latestSliderPctRef.set(s.volume)
                    s.copy(ymusic = nextYm, eq = nextEq)
                }
                activeDevice?.let { dev ->
                    val fw = s.fwVersion.ifBlank { s.ota.currentVersion }
                    val spkKey = "${dev.address}|${dev.name}|${s.model}|${s.codename}|$fw"
                    if (lastSavedSpeakerKeyRef.getAndSet(spkKey) != spkKey) {
                        savedSpeakers = storage.upsertSpeaker(
                            SavedSpeaker(
                                mac = dev.address,
                                name = dev.name ?: s.model,
                                model = s.model,
                                codename = s.codename,
                                fwVersion = fw,
                                lastSeenTs = System.currentTimeMillis()
                            )
                        )
                    }
                }
            },
            onVolumePush = { v, m ->
                val nowMs = System.currentTimeMillis()
                val wantVol = pendingVolRef.get()
                if (wantVol >= 0 && v == wantVol) pendingVolRef.set(-1)
                val stale = (nowMs - lastVolumeDragRef.get() < 1200L) ||
                    (wantVol >= 0 && nowMs < pendingVolUntilRef.get() && v != wantVol)
                if (!stale) {
                    sliderVol = v.toFloat()
                    latestSliderPctRef.set(v)
                    status = status.copy(volume = v, mute = m)
                }
            },
            onButtonsPush = { ap, mm ->
                status = status.copy(actionPressed = ap, micMuted = mm)
            },
            onOtaUpdate = { ota -> status = status.copy(ota = ota) },
            onYMusicSearchResults = { tracks, albums ->
                ymSearchResults = tracks
                ymAlbumResults = albums
            },
            onYMusicOrbsUpdate = { orbs -> ymOrbs = orbs },
            onYMusicCollectionUpdate = { col -> ymCollection = col },
            onYMusicUpdate = { ym ->
                val nowMs = System.currentTimeMillis()
                // Ynison-style monotonic sequence guard: reject older snapshots from in-flight polls!
                if (ym.seq > 0L && ym.seq < lastYmSeqRef.get()) return@BtControlClient
                val rejectedOld = nowMs < rejectedUntilRef.get() && (
                    (ym.title.isNotBlank() && ym.title == rejectedOldTitleRef.get()) ||
                    (ym.trackId.isNotBlank() && ym.trackId == rejectedOldTrackIdRef.get())
                )
                if (rejectedOld) return@BtControlClient
                if (ym.seq > lastYmSeqRef.get()) lastYmSeqRef.set(ym.seq)
                val wantState = pendingPlayStateRef.get()
                val mergedYm = if (wantState != null && nowMs < pendingPlayStateUntilRef.get() && ym.state != wantState) {
                    ym.copy(state = wantState)
                } else {
                    if (wantState != null && ym.state == wantState) pendingPlayStateRef.set(null)
                    ym
                }
                val locked = nowMs - lastUserActionRef.get() < 1600L
                val leavingLoading = status.ymusic.state == "loading" && mergedYm.state != "loading"
                if (!locked || leavingLoading || (mergedYm.title.isNotBlank() && mergedYm.title != status.ymusic.title) || mergedYm.state == wantState || isTrackTransitioning) {
                    status = status.copy(ymusic = mergedYm)
                    if (isTrackTransitioning && mergedYm.trackId.isNotBlank() && !mergedYm.trackId.startsWith("opt_") && mergedYm.state != "loading") {
                        isTrackTransitioning = false
                    }
                }
            },
            onYMusicSeekRejected = { id ->
                if (pendingSeek?.id == id) pendingSeek = null
            },
            onWeatherForecast = { weatherForecast = it },
            onTimersUpdate = { list -> timers = list },
            onAlarmsUpdate = { list -> alarms = list },
            onAlertSoundsUpdate = { a, t, list ->
                alarmSound = a
                timerSound = t
                if (list.isNotEmpty()) alertSounds = list
            },
            onAtriPluginsUpdate = { available, plugins ->
                atriPluginSupport = available
                atriPlugins = plugins
            },
            onRelayInfo = { did, gw, tok ->
                val updated = relayConfig.copy(
                    deviceId = did,
                    gatewayUrl = gw.ifBlank { relayConfig.gatewayUrl },
                    token = tok.ifBlank { relayConfig.token }
                )
                relayConfig = updated
                storage.saveRelayConfig(updated)
            },
            onBtSpeakerPush = { enabled -> status = status.copy(btSpeakerMode = enabled) },
            onTermE2eeState = { ok, msg ->
                termE2eeReady = ok
                termE2eeStatus = msg
            },
            onTermE2eeOutput = { out ->
                val combined = (termOutputLog + "\n" + out).trim()
                termOutputLog = if (combined.length > 6000) combined.takeLast(6000) else combined
            },
            onLoadPinnedStationKey = { did -> storage.loadPinnedStationKey(did) },
            onPinStationKey = { did, pub -> storage.savePinnedStationKey(did, pub) },
            onMessage = { msg, isError ->
                if (isError && msg.isNotBlank()) {
                    scope.launch {
                        snackbarHostState.showSnackbar(msg, duration = SnackbarDuration.Short)
                    }
                }
            },
            onConnectionState = { ok, msg, dev ->
                val wasConnected = connected
                connected = ok
                connText = msg
                activeDevice = dev
                if (ok) {
                    autoConnectState = "connected"
                    connectingMac = null
                } else {
                    val isProgressMsg = msg.startsWith("Ищем", ignoreCase = true) ||
                        msg.startsWith("Проверяем", ignoreCase = true) ||
                        msg.startsWith("Подключ", ignoreCase = true)
                    when {
                        msg == "Не колонка AtriOS" -> {
                            autoConnectState = "failed"
                            connectingMac = null
                        }
                        msg == "Не подключено" -> {
                            if (autoConnectState != "manual") autoConnectState = "idle"
                            connectingMac = null
                        }
                        isProgressMsg -> {
                            if (autoConnectState != "manual") autoConnectState = "trying"
                            if (dev != null) connectingMac = dev.address
                        }
                        else -> {
                            if (autoConnectState != "manual") autoConnectState = "failed"
                            connectingMac = null
                        }
                    }
                    if (wasConnected) {
                        timers = emptyList()
                        alarms = emptyList()
                        ymSearchResults = emptyList()
                        ymAlbumResults = emptyList()
                        ymCollection = YMusicCollection()
                        termE2eeReady = false
                        termE2eeStatus = "E2EE не подключён (X25519 + ChaCha20)"
                    }
                }
            }
        ).also { c ->
            c.setSavedRelayConfig(relayConfig.gatewayUrl, relayConfig.deviceId, relayConfig.token)
            val savedYmTok = storage.loadYMusicToken().takeIf { it.isNotBlank() && !it.startsWith("http") }.orEmpty()
            if (savedYmTok.isNotBlank()) c.setDirectYMusicAuth(savedYmTok)
        }
    }

    fun dispatchVolumeLive(vol: Float, forceCommit: Boolean = false) {
        val nowMs = System.currentTimeMillis()
        lastVolumeDragRef.set(nowMs)
        val clamped = vol.coerceIn(0f, 100f)
        val pct = clamped.roundToInt()
        latestSliderPctRef.set(pct)
        sliderVol = clamped
        pendingVolRef.set(pct)
        pendingVolUntilRef.set(nowMs + 3500L)
        status = status.copy(volume = pct, mute = pct == 0)
        val changed = pct != lastVolumeSentPctRef.get()
        if ((forceCommit && changed) || (pct == 0 && changed) || (changed && nowMs - lastVolumeSentRef.get() >= 110L)) {
            lastVolumeSentRef.set(nowMs)
            lastVolumeSentPctRef.set(pct)
            client.setVolume(pct)
        }
    }

    LaunchedEffect(connected, status.ymusic.loggedIn) {
        if (!connected || status.ymusic.loggedIn || ymExplicitLogoutRef.get()) return@LaunchedEffect
        val savedTok = storage.loadYMusicToken().takeIf { it.isNotBlank() && !it.startsWith("http") }
            ?: accountState.vault.yandexMusicToken.takeIf { it.isNotBlank() && !it.startsWith("http") }
            ?: return@LaunchedEffect
        delay(1200)
        if (connected && !status.ymusic.loggedIn && !ymExplicitLogoutRef.get()) {
            client.setDirectYMusicAuth(savedTok)
            client.ymusicLogin(savedTok)
        }
    }

    LaunchedEffect(pendingSeek?.id, connected) {
        val request = pendingSeek ?: return@LaunchedEffect
        if (!connected) return@LaunchedEffect
        delay(120)
        client.ymusicStatus()
        repeat(30) {
            delay(350)
            if (pendingSeek?.id != request.id) return@LaunchedEffect
            client.ymusicStatus()
        }
        if (pendingSeek?.id == request.id) {
            pendingSeek = null
            snackbarHostState.showSnackbar("Колонка не подтвердила перемотку")
        }
    }

    fun dispatchYMusicPlay(mode: String, query: String? = null) {
        val nowMs = System.currentTimeMillis()
        lastUserActionRef.set(nowMs)
        pendingPlayStateRef.set(null)
        status = status.copy(ymusic = status.ymusic.copy(mode = mode, state = "loading", error = null))
        client.ymusicPlay(mode, query)
        trackTransitionJobRef.getAndSet(
            scope.launch {
                delay(200)
                client.ymusicStatus()
                delay(600)
                if (status.ymusic.state == "loading") {
                    client.ymusicStatus()
                }
            }
        )?.cancel()
    }

    fun dispatchYMusicControl(action: String) {
        val nowMs = System.currentTimeMillis()
        // Guard forward/backward skip against accidental double-triggers while an optimistic transition is in flight
        if (action == "next") {
            if (isTrackTransitioning || nowMs - lastNextSkipMsRef.get() < 500L) return
            lastNextSkipMsRef.set(nowMs)
        }
        if (action == "prev") {
            if (!status.ymusic.canPrev || isTrackTransitioning) return
        }
        lastUserActionRef.set(nowMs)
        val cur = status.ymusic
        when (action) {
            "pause" -> {
                pendingPlayStateRef.set("paused")
                pendingPlayStateUntilRef.set(nowMs + 1600L)
                status = status.copy(ymusic = cur.copy(state = "paused"))
            }
            "play" -> {
                pendingPlayStateRef.set("playing")
                pendingPlayStateUntilRef.set(nowMs + 1600L)
                status = status.copy(ymusic = cur.copy(state = "playing"))
            }
            "repeat" -> status = status.copy(ymusic = cur.copy(repeat = !cur.repeat))
            "like" -> status = status.copy(ymusic = cur.copy(liked = !cur.liked))
            "next" -> {
                isTrackTransitioning = true
                liveElapsedMs = 0L
                rejectedOldTitleRef.set(cur.title.ifBlank { null })
                rejectedOldTrackIdRef.set(cur.trackId.takeIf { it.isNotBlank() && !it.startsWith("opt_") })
                rejectedUntilRef.set(nowMs + 4500L)
                if (cur.nextTitle.isNotBlank()) {
                    status = status.copy(
                        ymusic = cur.copy(
                            state = "loading",
                            trackId = "opt_next_${nowMs}",
                            title = cur.nextTitle,
                            artist = cur.nextArtist,
                            coverUrl = cur.nextCoverUrl.ifBlank { cur.coverUrl },
                            nextTitle = "",
                            nextArtist = "",
                            nextCoverUrl = "",
                            prevTitle = cur.title,
                            prevArtist = cur.artist,
                            prevCoverUrl = cur.coverUrl,
                            canPrev = true,
                            durationMs = 0L,
                            positionMs = 0L
                        )
                    )
                } else {
                    status = status.copy(ymusic = cur.copy(state = "loading", durationMs = 0L, positionMs = 0L))
                }
            }
            "prev" -> {
                isTrackTransitioning = true
                liveElapsedMs = 0L
                rejectedOldTitleRef.set(cur.title.ifBlank { null })
                rejectedOldTrackIdRef.set(cur.trackId.takeIf { it.isNotBlank() && !it.startsWith("opt_") })
                rejectedUntilRef.set(nowMs + 4500L)
                if (cur.prevTitle.isNotBlank()) {
                    status = status.copy(
                        ymusic = cur.copy(
                            state = "loading",
                            trackId = "opt_prev_${nowMs}",
                            title = cur.prevTitle,
                            artist = cur.prevArtist,
                            coverUrl = cur.prevCoverUrl.ifBlank { cur.coverUrl },
                            nextTitle = cur.title,
                            nextArtist = cur.artist,
                            nextCoverUrl = cur.coverUrl,
                            prevTitle = "",
                            prevArtist = "",
                            prevCoverUrl = "",
                            durationMs = 0L,
                            positionMs = 0L
                        )
                    )
                } else {
                    status = status.copy(ymusic = cur.copy(state = "loading", durationMs = 0L, positionMs = 0L))
                }
            }
        }
        client.ymusicControl(action)
        if (action == "next" || action == "prev") {
            trackTransitionJobRef.getAndSet(
                scope.launch {
                    delay(200)
                    client.ymusicStatus()
                    delay(600)
                    if (status.ymusic.state == "loading") {
                        client.ymusicStatus()
                    }
                    isTrackTransitioning = false
                }
            )?.cancel()
        }
    }

    val bondedDevices: List<BluetoothDevice> = remember(hasPerms, adapter, connected, bondedRefreshSeq) {
        if (hasPerms && adapter != null) adapter.bondedDevices.toList() else emptyList()
    }

    // Auto-poll while speaker reports "loading" so UI immediately transitions to "playing" without needing a tap
    LaunchedEffect(connected, status.ymusic.state) {
        if (connected && status.ymusic.state == "loading") {
            repeat(15) {
                delay(800L)
                if (!connected || status.ymusic.state != "loading") return@LaunchedEffect
                client.ymusicStatus()
            }
        }
    }

    // System Back gesture navigates cleanly inside the app instead of closing it!
    BackHandler(
        enabled = showAddSpeakerSheet || showVolumeSheet || showEqSheet ||
            (selectedTab == AppTab.HOME && openedSpeakerMac != null) ||
            (selectedTab == AppTab.SETTINGS && appSettingsPage != AppSettingsPage.ROOT) ||
            selectedTab != AppTab.HOME
    ) {
        when {
            showAddSpeakerSheet -> showAddSpeakerSheet = false
            showEqSheet -> showEqSheet = false
            showVolumeSheet -> showVolumeSheet = false
            selectedTab == AppTab.HOME && openedSpeakerMac != null -> {
                when {
                    speakerTab == SpeakerTab.SETTINGS && speakerSettingsPage != SpeakerSettingsPage.ROOT -> {
                        speakerSettingsPage = speakerSettingsPage.parent ?: SpeakerSettingsPage.ROOT
                    }
                    speakerTab != SpeakerTab.CONTROL -> {
                        speakerTab = SpeakerTab.CONTROL
                    }
                    else -> {
                        openedSpeakerMac = null
                        speakerTab = SpeakerTab.CONTROL
                        speakerSettingsPage = SpeakerSettingsPage.ROOT
                    }
                }
            }
            selectedTab == AppTab.SETTINGS && appSettingsPage != AppSettingsPage.ROOT -> {
                appSettingsPage = AppSettingsPage.ROOT
            }
            selectedTab != AppTab.HOME -> {
                selectedTab = AppTab.HOME
            }
        }
    }

    // Silent background auto-connect to any available transport (BT first, then Internet Relay)
    LaunchedEffect(autoAttemptSeq, hasPerms) {
        if (connected || autoConnectState == "manual") return@LaunchedEffect
        val saved = storage.loadSpeakers()
        val relay = storage.loadRelayConfig()

        val btTarget = if (hasPerms && adapter?.isEnabled == true) {
            val bonded = adapter.bondedDevices.orEmpty()
            saved.firstNotNullOfOrNull { s -> bonded.firstOrNull { it.address.equals(s.mac, ignoreCase = true) } }
                ?: bonded.firstOrNull { (it.name ?: "").contains("Atri", ignoreCase = true) }
        } else null

        val hasRelay = relay.gatewayUrl.startsWith("https://") && relay.deviceId.isNotBlank() && relay.token.isNotBlank()
        if (btTarget == null && !hasRelay) {
            autoConnectState = "idle"
            connectingMac = null
            return@LaunchedEffect
        }

        val btCooldownElapsed = (System.currentTimeMillis() - lastBtAutoAttemptMs) >= 12_000L
        val canTryBt = btTarget != null && (lastBtAutoAttemptMs == 0L || btCooldownElapsed)

        // If Relay loop is already polling and BT is on cooldown (or unavailable), do not flip back to "trying"
        if (client.isRelayActive() && !canTryBt) {
            if (autoConnectState == "trying") autoConnectState = "failed"
            connectingMac = null
            return@LaunchedEffect
        }

        autoConnectState = "trying"
        if (canTryBt && btTarget != null) {
            lastBtAutoAttemptMs = System.currentTimeMillis()
            connectingMac = btTarget.address
            client.connect(btTarget, failFast = hasRelay)
            val deadline = System.currentTimeMillis() + if (hasRelay) 4800L else 5500L
            while (!connected && System.currentTimeMillis() < deadline) {
                if (hasRelay && client.btLastAttemptFailed.get()) break
                delay(100)
            }
            if (connected) return@LaunchedEffect
        }

        if (hasRelay) {
            connectingMac = null
            client.connectRelay(relay.gatewayUrl, relay.deviceId, relay.token)
            val deadline = System.currentTimeMillis() + 6500L
            while (!connected && System.currentTimeMillis() < deadline) delay(150)
            if (connected) return@LaunchedEffect
        }

        connectingMac = null
        if (!connected && autoConnectState != "manual") autoConnectState = "failed"
    }

    // Persistent auto-reconnect watchdog if connection ever drops unexpectedly.
    // Even while Relay is polling offline, retry bonded BT speaker every ~12s when Relay hasn't found it online.
    LaunchedEffect(connected, autoConnectState) {
        if (!connected && autoConnectState == "failed") {
            if (!client.isRelayActive()) {
                delay(5000L)
                if (!connected && autoConnectState == "failed" && !client.isRelayActive()) {
                    autoAttemptSeq++
                }
            } else {
                val btTarget = if (hasPerms && adapter?.isEnabled == true) {
                    val saved = storage.loadSpeakers()
                    val bonded = adapter.bondedDevices.orEmpty()
                    saved.firstNotNullOfOrNull { s -> bonded.firstOrNull { it.address.equals(s.mac, ignoreCase = true) } }
                        ?: bonded.firstOrNull { (it.name ?: "").contains("Atri", ignoreCase = true) }
                } else null
                if (btTarget != null) {
                    val elapsed = System.currentTimeMillis() - lastBtAutoAttemptMs
                    val waitMs = (12_000L - elapsed).coerceAtLeast(1000L)
                    delay(waitMs)
                    if (!connected && autoConnectState == "failed") {
                        autoAttemptSeq++
                    }
                }
            }
        }
    }

    LaunchedEffect(connected) {
        if (connected) {
            lastBtAutoAttemptMs = 0L
            // BtControlClient.connect() and startRelayLoop() already fetch get_status, get_timers, get_alarms
            client.ymusicOrbs()
        }
    }

    // Automatically restore relayConfig from encrypted AtriOS Vault on startup after reinstall
    LaunchedEffect(accountState.loggedIn, accountState.vault.relayDeviceId, accountState.vault.relayToken) {
        val v = accountState.vault
        if (accountState.loggedIn && relayConfig.deviceId.isBlank() && v.relayDeviceId.isNotBlank() && v.relayToken.isNotBlank()) {
            val restored = RelayConfig(
                gatewayUrl = v.relayUrl.ifBlank { "https://ai.leftymods.tech" },
                deviceId = v.relayDeviceId,
                token = v.relayToken
            )
            relayConfig = restored
            storage.saveRelayConfig(restored)
            if (!connected && !client.isRelayActive()) {
                autoConnectState = "trying"
                client.connectRelay(restored.gatewayUrl, restored.deviceId, restored.token)
            }
        }
    }

    // Automatically persist relayConfig into encrypted AtriOS Vault whenever logged in and configured
    LaunchedEffect(accountState.loggedIn, relayConfig.deviceId, relayConfig.token, relayConfig.gatewayUrl) {
        if (accountState.loggedIn && relayConfig.deviceId.isNotBlank() && relayConfig.token.isNotBlank()) {
            val v = accountState.vault
            val spkName = activeDevice?.name?.takeIf { it.isNotBlank() } ?: status.model.ifBlank { "AtriStation" }
            if (v.relayDeviceId != relayConfig.deviceId || v.relayToken != relayConfig.token || v.relayUrl != relayConfig.gatewayUrl) {
                val updated = v.copy(
                    relayDeviceId = relayConfig.deviceId,
                    relayToken = relayConfig.token,
                    relayUrl = relayConfig.gatewayUrl,
                    speakerName = spkName
                )
                withContext(Dispatchers.IO) { accountClient.saveVault(updated) }
                    .onSuccess { accountState = it }
            }
        }
    }

    LaunchedEffect(connected) {
        // Continuously sync ymusic_status on BT/LAN transport (even when idle, so playback started
        // in official Yandex Music via Ynison appears immediately in our app!)
        while (connected) {
            if (!client.isRelayActive()) {
                val intervalMs = if (status.ymusic.state == "playing" || status.ymusic.state == "loading") 700L else 1500L
                delay(intervalMs)
                client.ymusicStatus()
            } else {
                delay(1500L)
            }
        }
    }

    DisposableEffect(Unit) { onDispose { client.disconnect(silent = true) } }

    val uniqueSavedSpeakers = remember(savedSpeakers) {
        savedSpeakers.distinctBy { it.mac.trim().uppercase() }
    }
    val connectedMac: String? = if (connected) {
        activeDevice?.address
            ?: uniqueSavedSpeakers.firstOrNull()?.mac
            ?: "__active__"
    } else null
    val isConnecting = !connected && autoConnectState == "trying"
    val curAppVer = remember { AppUpdater.currentVersionName(context) }
    val curAppCode = remember {
        try {
            val pkg = context.packageManager.getPackageInfo(context.packageName, 0)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) pkg.longVersionCode else @Suppress("DEPRECATION") pkg.versionCode.toLong()
        } catch (_: Exception) {
            0L
        }
    }

    Box(modifier = Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
        Scaffold(
            containerColor = MaterialTheme.colorScheme.background,
            contentWindowInsets = WindowInsets(0, 0, 0, 0),
            snackbarHost = {
                SnackbarHost(snackbarHostState) { data ->
                    val dismissState = rememberSwipeToDismissBoxState(
                        confirmValueChange = { value ->
                            if (value != SwipeToDismissBoxValue.Settled) {
                                data.dismiss()
                                true
                            } else false
                        }
                    )
                    SwipeToDismissBox(
                        state = dismissState,
                        backgroundContent = {},
                        content = {
                            Surface(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(horizontal = 16.dp, vertical = 6.dp),
                                shape = RoundedCornerShape(16.dp),
                                color = Color(0xFF281A20),
                                border = BorderStroke(1.dp, Color(0x44EF6565)),
                                shadowElevation = 10.dp
                            ) {
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .padding(start = 14.dp, end = 6.dp, top = 10.dp, bottom = 10.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(10.dp)
                                ) {
                                    Icon(
                                        imageVector = Icons.Rounded.Info,
                                        contentDescription = null,
                                        tint = Color(0xFFFFB4BE),
                                        modifier = Modifier.size(18.dp)
                                    )
                                    Text(
                                        text = data.visuals.message,
                                        color = Color(0xFFFFF2F4),
                                        fontSize = 13.sp,
                                        lineHeight = 18.sp,
                                        modifier = Modifier.weight(1f)
                                    )
                                    IconButton(
                                        onClick = { data.dismiss() },
                                        modifier = Modifier.size(48.dp)
                                    ) {
                                        Icon(
                                            imageVector = Icons.Rounded.Close,
                                            contentDescription = "Закрыть",
                                            tint = Color(0xFFFFB4BE),
                                            modifier = Modifier.size(17.dp)
                                        )
                                    }
                                }
                            }
                        }
                    )
                }
            },
            bottomBar = {
                val dockBg = when (surfaceMode) {
                    SurfaceMode.LIGHT -> Color(0xF5FFFFFF)
                    SurfaceMode.OLED -> Color(0xF50B0B10)
                    SurfaceMode.DARK -> if (palette.isYandexOriginal) Color(0xF517171B) else Color(0xF51D1F28)
                }
                val dockBorder = when (surfaceMode) {
                    SurfaceMode.LIGHT -> Color.Black.copy(alpha = 0.08f)
                    SurfaceMode.OLED -> Color.White.copy(alpha = 0.11f)
                    SurfaceMode.DARK -> Color.White.copy(alpha = 0.09f)
                }
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .navigationBarsPadding()
                        .padding(horizontal = 16.dp, vertical = 10.dp),
                    contentAlignment = Alignment.Center
                ) {
                    Surface(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(64.dp),
                        shape = RoundedCornerShape(28.dp),
                        color = dockBg,
                        border = BorderStroke(1.dp, dockBorder),
                        shadowElevation = if (surfaceMode == SurfaceMode.LIGHT) 10.dp else 14.dp
                    ) {
                        val inSpeakerView = selectedTab == AppTab.HOME && openedSpeakerMac != null
                        AnimatedContent(
                            targetState = inSpeakerView,
                            transitionSpec = {
    if (reducedMotion) {
        EnterTransition.None togetherWith ExitTransition.None
    } else {
                                val enterOffset = if (targetState) 1 else -1
                                (slideInVertically(
                                    animationSpec = spring(dampingRatio = 1f, stiffness = 380f)
                                ) { (it * 0.55f).toInt() * enterOffset } +
                                    fadeIn(tween(200)))
                                    .togetherWith(
                                        slideOutVertically(
                                            animationSpec = spring(dampingRatio = 1f, stiffness = 420f)
                                        ) { -(it * 0.45f).toInt() * enterOffset } +
                                            fadeOut(tween(150))
                                    )

    }
                },
                            label = "bottomDockSwap"
                        ) { speakerDock ->
                            Row(
                                modifier = Modifier
                                    .fillMaxSize()
                                    .padding(horizontal = 8.dp),
                                horizontalArrangement = Arrangement.SpaceEvenly,
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                if (speakerDock) {
                                    SpeakerTab.entries.forEach { tab ->
                                        val sel = speakerTab == tab
                                        val activeBg by animateColorAsState(
                                            if (sel) palette.accent.copy(alpha = 0.16f) else Color.Transparent,
                                            tween(TypeUI.MotionFastMs),
                                            label = "speakerNavBg"
                                        )
                                        val itemTint by animateColorAsState(
                                            if (sel) palette.accent else TypeUI.TextSecondary,
                                            tween(TypeUI.MotionFastMs),
                                            label = "speakerNavTint"
                                        )
                                        // Selection uses color + background only; scaling icons makes navigation feel unstable.
                                        Column(
                                            modifier = Modifier
                                                .weight(1f)
                                                .fillMaxHeight()
                                                .padding(vertical = 6.dp)
                                                .clip(RoundedCornerShape(22.dp))
                                                .background(activeBg)
                                                .clickable {
                                                    when (tab) {
                                                        SpeakerTab.CONTROL -> {
                                                            speakerTab = SpeakerTab.CONTROL
                                                            if (connected) client.ymusicStatus()
                                                        }
                                                        SpeakerTab.TIMERS -> {
                                                            speakerTab = SpeakerTab.TIMERS
                                                            if (connected) {
                                                                client.getTimers()
                                                                client.getAlarms(); client.getAlertSounds()
                                                            }
                                                        }
                                                        SpeakerTab.SETTINGS -> {
                                                            speakerTab = SpeakerTab.SETTINGS
                                                            speakerSettingsPage = SpeakerSettingsPage.ROOT
                                                            if (connected) client.otaStatus()
                                                        }
                                                    }
                                                },
                                            horizontalAlignment = Alignment.CenterHorizontally,
                                            verticalArrangement = Arrangement.Center
                                        ) {
                                            Icon(
                                                imageVector = tab.icon,
                                                contentDescription = tab.label,
                                                tint = itemTint,
                                                modifier = Modifier.size(22.dp)
                                            )
                                            Spacer(Modifier.height(2.dp))
                                            Text(
                                                text = tab.label,
                                                color = itemTint,
                                                fontSize = 11.sp,
                                                fontWeight = FontWeight.Medium,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis
                                            )
                                        }
                                    }
                                } else {
                                    AppTab.entries.forEach { tab ->
                                        val sel = selectedTab == tab
                                        val activeBg by animateColorAsState(
                                            if (sel) palette.accent.copy(alpha = 0.16f) else Color.Transparent,
                                            tween(TypeUI.MotionFastMs),
                                            label = "navBg"
                                        )
                                        val itemTint by animateColorAsState(
                                            if (sel) palette.accent else TypeUI.TextSecondary,
                                            tween(TypeUI.MotionFastMs),
                                            label = "navTint"
                                        )
                                        // Selection uses color + background only; scaling icons makes navigation feel unstable.
                                        Column(
                                            modifier = Modifier
                                                .weight(1f)
                                                .fillMaxHeight()
                                                .padding(vertical = 6.dp)
                                                .clip(RoundedCornerShape(22.dp))
                                                .background(activeBg)
                                                .clickable {
                                                    if (tab == AppTab.HOME && selectedTab == AppTab.HOME) {
                                                        openedSpeakerMac = null
                                                        speakerTab = SpeakerTab.CONTROL
                                                        speakerSettingsPage = SpeakerSettingsPage.ROOT
                                                    }
                                                    selectedTab = tab
                                                    if (tab == AppTab.SETTINGS) appSettingsPage = AppSettingsPage.ROOT
                                                    when (tab) {
                                                        AppTab.HOME -> if (connected) client.ymusicStatus()
                                                        AppTab.INTEGRATIONS -> {
                                                            if (connected) client.ymusicStatus()
                                                            if (accountState.loggedIn) {
                                                                scope.launch {
                                                                    withContext(Dispatchers.IO) { accountClient.syncVault() }
                                                                        .onSuccess { accountState = it }
                                                                }
                                                            }
                                                        }
                                                        AppTab.SETTINGS -> Unit
                                                    }
                                                },
                                            horizontalAlignment = Alignment.CenterHorizontally,
                                            verticalArrangement = Arrangement.Center
                                        ) {
                                            Icon(
                                                imageVector = tab.icon,
                                                contentDescription = tab.label,
                                                tint = itemTint,
                                                modifier = Modifier.size(22.dp)
                                            )
                                            Spacer(Modifier.height(2.dp))
                                            Text(
                                                text = tab.label,
                                                color = itemTint,
                                                fontSize = 11.sp,
                                                fontWeight = FontWeight.Medium,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        ) { pad ->
                AnimatedContent(
                    targetState = selectedTab,
                    modifier = Modifier.fillMaxSize().padding(pad),
                    transitionSpec = {
                        val dir = if (targetState.ordinal >= initialState.ordinal) 1 else -1
                        atriSharedAxisX(dir, reducedMotion)
},
                    label = "tabTransition"
                ) { currentTab ->
                    val currentDeviceId = relayConfig.deviceId
                    val currentSpeakerName = activeDevice?.name?.takeIf { it.isNotBlank() } ?: "AtriStation"
                    val transportLabel = if (client.isRelayActive()) "В сети" else "В сети • Bluetooth"

                    @Composable
                    fun RenderIntegrations(onBack: (() -> Unit)? = null) {
                            IntegrationsScreen(
                                accountState = accountState,
                                accountBusy = accountBusy,
                                accountError = accountError,
                                currentDeviceId = currentDeviceId,
                                currentSpeakerName = currentSpeakerName,
                                ymStatus = status.ymusic,
                                palette = palette,
                                onAccountRegister = { u, p ->
                                    accountBusy = true; accountError = null
                                    scope.launch {
                                        val initVault = AtriVaultData(
                                            yandexMusicToken = storage.loadYMusicToken(),
                                            yandexMusicLogin = status.ymusic.login,
                                            boundDeviceIds = if (currentDeviceId.isNotBlank()) listOf(currentDeviceId) else emptyList(),
                                            relayDeviceId = relayConfig.deviceId,
                                            relayToken = relayConfig.token,
                                            relayUrl = relayConfig.gatewayUrl,
                                            speakerName = currentSpeakerName,
                                            spotifyEnabled = accountState.vault.spotifyEnabled,
                                            spotifyClientId = accountState.vault.spotifyClientId,
                                            spotifyToken = accountState.vault.spotifyToken,
                                            soundCloudToken = accountState.vault.soundCloudToken
                                        )
                                        val res = withContext(Dispatchers.IO) { accountClient.register(u, p, initVault) }
                                        res.onSuccess { st ->
                                            accountState = st
                                            if (currentDeviceId.isNotBlank()) {
                                                withContext(Dispatchers.IO) { accountClient.bindDevice(currentDeviceId, currentSpeakerName) }
                                                    .onSuccess { devs -> accountState = accountState.copy(devices = devs) }
                                            }
                                        }.onFailure { accountError = it.message?.takeIf { m -> m.isNotBlank() } ?: "Ошибка: ${it.javaClass.simpleName}" }
                                        accountBusy = false
                                    }
                                },
                                onAccountLogin = { u, p ->
                                    accountBusy = true; accountError = null
                                    val prevUser = accountState.username
                                    scope.launch {
                                        val res = withContext(Dispatchers.IO) { accountClient.login(u, p) }
                                        res.onSuccess { st ->
                                            if (prevUser.isNotBlank() && !prevUser.equals(st.username, ignoreCase = true)) {
                                                storage.clearSensitiveTokens()
                                                client.setDirectYMusicAuth("")
                                                relayConfig = storage.loadRelayConfig()
                                            }
                                            accountState = st
                                            val v = st.vault
                                            if (v.relayDeviceId.isNotBlank() && v.relayToken.isNotBlank()) {
                                                val restored = RelayConfig(
                                                    gatewayUrl = v.relayUrl.ifBlank { "https://ai.leftymods.tech" },
                                                    deviceId = v.relayDeviceId,
                                                    token = v.relayToken
                                                )
                                                relayConfig = restored
                                                storage.saveRelayConfig(restored)
                                                if (!connected && !client.isRelayActive()) {
                                                    autoConnectState = "trying"
                                                    client.connectRelay(restored.gatewayUrl, restored.deviceId, restored.token)
                                                }
                                            }
                                            val tok = v.yandexMusicToken
                                            if (tok.isNotBlank() && !status.ymusic.loggedIn) {
                                                storage.saveYMusicToken(tok)
                                                client.setDirectYMusicAuth(tok)
                                                client.ymusicLogin(tok)
                                            }
                                        }.onFailure { accountError = it.message?.takeIf { m -> m.isNotBlank() } ?: "Ошибка: ${it.javaClass.simpleName}" }
                                        accountBusy = false
                                    }
                                },
                                onAccountSync = {
                                    accountBusy = true; accountError = null
                                    scope.launch {
                                        val res = withContext(Dispatchers.IO) { accountClient.syncVault() }
                                        res.onSuccess { st ->
                                            accountState = st
                                            val v = st.vault
                                            if (v.relayDeviceId.isNotBlank() && v.relayToken.isNotBlank()) {
                                                val restored = RelayConfig(
                                                    gatewayUrl = v.relayUrl.ifBlank { "https://ai.leftymods.tech" },
                                                    deviceId = v.relayDeviceId,
                                                    token = v.relayToken
                                                )
                                                relayConfig = restored
                                                storage.saveRelayConfig(restored)
                                                if (!connected && !client.isRelayActive()) {
                                                    autoConnectState = "trying"
                                                    client.connectRelay(restored.gatewayUrl, restored.deviceId, restored.token)
                                                }
                                            }
                                            val tok = v.yandexMusicToken
                                            if (tok.isNotBlank() && !status.ymusic.loggedIn) {
                                                storage.saveYMusicToken(tok)
                                                client.setDirectYMusicAuth(tok)
                                                client.ymusicLogin(tok)
                                            }
                                        }.onFailure { accountError = it.message?.takeIf { m -> m.isNotBlank() } ?: "Ошибка: ${it.javaClass.simpleName}" }
                                        accountBusy = false
                                    }
                                },
                                onAccountLogout = {
                                    scope.launch {
                                        withContext(Dispatchers.IO) { accountClient.logout() }
                                        storage.clearSensitiveTokens()
                                        client.setDirectYMusicAuth("")
                                        relayConfig = storage.loadRelayConfig()
                                        accountState = AtriAccountState()
                                    }
                                },
                                onBindCurrentSpeaker = {
                                    if (currentDeviceId.isNotBlank()) {
                                        accountBusy = true
                                        scope.launch {
                                            withContext(Dispatchers.IO) { accountClient.bindDevice(currentDeviceId, currentSpeakerName) }
                                                .onSuccess { devs -> accountState = accountState.copy(devices = devs) }
                                                .onFailure { accountError = it.message?.takeIf { m -> m.isNotBlank() } ?: "Ошибка: ${it.javaClass.simpleName}" }
                                            accountBusy = false
                                        }
                                    }
                                },
                                onUnbindSpeaker = { did ->
                                    accountBusy = true
                                    scope.launch {
                                        withContext(Dispatchers.IO) { accountClient.unbindDevice(did) }
                                            .onSuccess { devs -> accountState = accountState.copy(devices = devs) }
                                            .onFailure { accountError = it.message?.takeIf { m -> m.isNotBlank() } ?: "Ошибка: ${it.javaClass.simpleName}" }
                                        accountBusy = false
                                    }
                                },
                                onYandexLoginToken = { tok ->
                                    ymExplicitLogoutRef.set(false)
                                    storage.saveYMusicToken(tok)
                                    status = status.copy(ymusic = status.ymusic.copy(loggedIn = true))
                                    client.setDirectYMusicAuth(tok)
                                    client.ymusicLogin(tok)
                                    if (accountState.loggedIn) {
                                        scope.launch {
                                            val updated = accountState.vault.copy(yandexMusicToken = tok)
                                            withContext(Dispatchers.IO) { accountClient.saveVault(updated) }
                                                .onSuccess { accountState = it }
                                        }
                                    }
                                },
                                onPlayRadio = { name, url ->
                                    dispatchYMusicPlay("radio", url)
                                    status = status.copy(ymusic = status.ymusic.copy(mode = "radio", title = name, state = "loading"))
                                },
                                onStopRadio = { dispatchYMusicControl("pause") },
                                onYandexLogout = {
                                    ymExplicitLogoutRef.set(true)
                                    storage.saveYMusicToken("")
                                    status = status.copy(ymusic = status.ymusic.copy(loggedIn = false, login = "", displayName = ""))
                                    client.ymusicLogout()
                                    if (accountState.loggedIn) {
                                        scope.launch {
                                            val updated = accountState.vault.copy(yandexMusicToken = "", yandexMusicLogin = "")
                                            withContext(Dispatchers.IO) { accountClient.saveVault(updated) }
                                                .onSuccess { accountState = it }
                                        }
                                    }
                                },
                                onToggleYnison = { enabled ->
                                    status = status.copy(ymusic = status.ymusic.copy(ynisonEnabled = enabled))
                                    client.setYnisonEnabled(enabled)
                                },
                                hasSavedYandexToken = !ymExplicitLogoutRef.get() && (
                                    storage.loadYMusicToken().let { it.isNotBlank() && !it.startsWith("http") } ||
                                        accountState.vault.yandexMusicToken.let { it.isNotBlank() && !it.startsWith("http") }
                                    ),
                                onYandexQuickReconnect = {
                                    val savedTok = storage.loadYMusicToken().takeIf { it.isNotBlank() && !it.startsWith("http") }
                                        ?: accountState.vault.yandexMusicToken.takeIf { it.isNotBlank() && !it.startsWith("http") }
                                    if (savedTok != null) {
                                        ymExplicitLogoutRef.set(false)
                                        status = status.copy(ymusic = status.ymusic.copy(loggedIn = true))
                                        client.setDirectYMusicAuth(savedTok)
                                        client.ymusicLogin(savedTok)
                                        client.ymusicStatus()
                                    }
                                },
                                spotifyEnabled = accountState.vault.spotifyEnabled,
                                spotifyClientId = accountState.vault.spotifyClientId,
                                spotifyToken = accountState.vault.spotifyToken,
                                soundCloudToken = accountState.vault.soundCloudToken,
                                onSaveSpotify = { spEnabled, spClientId, spToken ->
                                    val updated = accountState.vault.copy(
                                        spotifyEnabled = spEnabled,
                                        spotifyClientId = spClientId.trim(),
                                        spotifyToken = spToken.trim()
                                    )
                                    accountState = accountState.copy(vault = updated)
                                    if (accountState.loggedIn) {
                                        scope.launch {
                                            withContext(Dispatchers.IO) { accountClient.saveVault(updated) }
                                                .onSuccess { accountState = it }
                                                .onFailure { accountError = it.message ?: "Ошибка сохранения Spotify" }
                                        }
                                    }
                                },
                                onSpotifyLogout = {
                                    val updated = accountState.vault.copy(
                                        spotifyEnabled = false,
                                        spotifyClientId = "",
                                        spotifyToken = ""
                                    )
                                    accountState = accountState.copy(vault = updated)
                                    if (accountState.loggedIn) {
                                        scope.launch {
                                            withContext(Dispatchers.IO) { accountClient.saveVault(updated) }
                                                .onSuccess { accountState = it }
                                                .onFailure { accountError = it.message ?: "Ошибка сброса Spotify" }
                                        }
                                    }
                                },
                                onSaveSoundCloud = { scToken ->
                                    val updated = accountState.vault.copy(
                                        soundCloudToken = scToken.trim()
                                    )
                                    accountState = accountState.copy(vault = updated)
                                    if (accountState.loggedIn) {
                                        scope.launch {
                                            withContext(Dispatchers.IO) { accountClient.saveVault(updated) }
                                                .onSuccess { accountState = it }
                                                .onFailure { accountError = it.message ?: "Ошибка сохранения SoundCloud" }
                                        }
                                    }
                                },
                                onSoundCloudLogout = {
                                    val updated = accountState.vault.copy(soundCloudToken = "")
                                    accountState = accountState.copy(vault = updated)
                                    if (accountState.loggedIn) {
                                        scope.launch {
                                            withContext(Dispatchers.IO) { accountClient.saveVault(updated) }
                                                .onSuccess { accountState = it }
                                                .onFailure { accountError = it.message ?: "Ошибка выхода из SoundCloud" }
                                        }
                                    }
                                },
                                onBack = onBack
                            )
                    }

                    when (currentTab) {
                        AppTab.HOME -> {
                            val homeProgress = if (status.ymusic.durationMs > 0L) {
                                val position = pendingSeek?.takeIf { it.trackId == status.ymusic.trackId }?.targetMs
                                    ?: liveElapsedMs
                                (position.toFloat() / status.ymusic.durationMs.toFloat()).coerceIn(0f, 1f)
                            } else 0f

                            AnimatedContent(
                                targetState = openedSpeakerMac,
                                transitionSpec = {
                                val enteringSpeaker = targetState != null && initialState == null
                                val dir = if (enteringSpeaker) 1 else -1
                                atriSharedAxisX(dir, reducedMotion)
},
                                label = "hubSpeakerTransition"
                            ) { activeSpeakerMac ->
                            if (activeSpeakerMac == null) {
                                AtriHomeHubScreen(
                                    palette = palette,
                                    savedSpeakers = uniqueSavedSpeakers,
                                    connectedMac = connectedMac,
                                    connectingMac = connectingMac,
                                    isConnecting = isConnecting,
                                    activeSpeakerName = currentSpeakerName,
                                    activeSpeakerRoom = status.room.orEmpty(),
                                    activeSpeakerVolume = sliderVol.roundToInt().coerceIn(0, 100),
                                    activeSpeakerPlaying = status.ymusic.state == "playing",
                                    activeSpeakerTrack = status.ymusic.title,
                                    hasZigbeeSpeakerOnline = (connected || connectedMac != null),
                                    onOpenSpeaker = { speaker ->
                                        openedSpeakerMac = speaker.mac
                                        speakerTab = SpeakerTab.CONTROL
                                        speakerSettingsPage = SpeakerSettingsPage.ROOT
                                        val isThisConnected = connected && connectedMac.equals(speaker.mac, ignoreCase = true)
                                        if (!isThisConnected) {
                                            val dev = if (BluetoothAdapter.checkBluetoothAddress(speaker.mac.uppercase())) runCatching { adapter?.getRemoteDevice(speaker.mac.uppercase()) }.getOrNull() else null
                                            val hasRelayCfg = relayConfig.gatewayUrl.startsWith("https://") && relayConfig.deviceId.isNotBlank() && relayConfig.token.isNotBlank()
                                            if (dev != null) {
                                                connectingMac = dev.address
                                                autoConnectState = "trying"
                                                client.connect(dev)
                                            } else if (hasRelayCfg) {
                                                if (!client.isRelayActive()) {
                                                    connectingMac = null
                                                    autoConnectState = "trying"
                                                    client.connectRelay(relayConfig.gatewayUrl, relayConfig.deviceId, relayConfig.token)
                                                }
                                            } else {
                                                scope.launch {
                                                    snackbarHostState.showSnackbar("Колонка «${speaker.name.ifBlank { speaker.mac }}» не найдена рядом по Bluetooth")
                                                }
                                            }
                                        }
                                    },
                                    onToggleConnectSpeaker = { speaker ->
                                        val isThisConnected = connected && connectedMac.equals(speaker.mac, ignoreCase = true)
                                        if (isThisConnected) {
                                            autoConnectState = "manual"
                                            connectingMac = null
                                            client.disconnect()
                                        } else {
                                            val dev = if (BluetoothAdapter.checkBluetoothAddress(speaker.mac.uppercase())) runCatching { adapter?.getRemoteDevice(speaker.mac.uppercase()) }.getOrNull() else null
                                            val hasRelayCfg = relayConfig.gatewayUrl.startsWith("https://") && relayConfig.deviceId.isNotBlank() && relayConfig.token.isNotBlank()
                                            if (dev != null) {
                                                connectingMac = dev.address
                                                autoConnectState = "trying"
                                                client.connect(dev)
                                            } else if (hasRelayCfg) {
                                                connectingMac = null
                                                autoConnectState = "trying"
                                                client.disconnect(silent = true)
                                                client.connectRelay(relayConfig.gatewayUrl, relayConfig.deviceId, relayConfig.token)
                                            } else {
                                                bondedRefreshSeq++
                                                showAddSpeakerSheet = true
                                            }
                                        }
                                    },
                                    onOpenActiveSpeaker = {
                                        openedSpeakerMac = connectedMac ?: "__active__"
                                        speakerTab = SpeakerTab.CONTROL
                                        speakerSettingsPage = SpeakerSettingsPage.ROOT
                                    },
                                    onOpenAddSpeaker = {
                                        bondedRefreshSeq++
                                        showAddSpeakerSheet = true
                                    }
                                )
                            } else {
                                val targetMac = activeSpeakerMac
                                val openedSavedSpeaker = uniqueSavedSpeakers.firstOrNull { it.mac.equals(targetMac, ignoreCase = true) }
                                val isOpenedSpeakerConnected = connected && (
                                    targetMac == "__active__" ||
                                        (activeDevice?.address.equals(targetMac, ignoreCase = true)) ||
                                        (activeDevice == null && client.isRelayActive())
                                    )
                                val isOpenedSpeakerConnecting = isConnecting && (
                                    connectingMac == null || connectingMac.equals(targetMac, ignoreCase = true)
                                    )
                                val openedSpeakerTitle = when {
                                    isOpenedSpeakerConnected -> currentSpeakerName
                                    openedSavedSpeaker != null && openedSavedSpeaker.name.isNotBlank() -> openedSavedSpeaker.name
                                    else -> "Яндекс Станция"
                                }

                                AnimatedContent(
                                    targetState = speakerTab,
                                    transitionSpec = {
                                        val dir = if (targetState.ordinal >= initialState.ordinal) 1 else -1
                                        atriSharedAxisX(dir, reducedMotion, slideFraction = 0.14f)
},
                                    label = "speakerTabTransition"
                                ) { curSpeakerTab ->
                                when (curSpeakerTab) {
                                    SpeakerTab.CONTROL -> {
                                        Box(modifier = Modifier.fillMaxSize()) {
                                            OfflineGuardBox(
                                                isOnline = isOpenedSpeakerConnected,
                                                onOfflineTap = showOfflineSnackbar,
                                                modifier = Modifier.fillMaxSize()
                                            ) {
                                                AtriHomeScreen(
                                                    status = status,
                                                    speakerName = openedSpeakerTitle,
                                                    transportLabel = if (isOpenedSpeakerConnected) transportLabel else "Не в сети",
                                                    embeddedInSpeakerView = true,
                                                    isSpeakerConnected = isOpenedSpeakerConnected,
                                                    accountState = accountState,
                                                    palette = palette,
                                                    volumePct = sliderVol.roundToInt().coerceIn(0, 100),
                                                    progressFrac = homeProgress,
                                                    orbs = ymOrbs,
                                                    onBlobTap = {
                                                        when {
                                                            status.ymusic.state == "loading" -> client.ymusicStatus()
                                                            status.ymusic.state == "playing" -> {
                                                                status = status.copy(ymusic = status.ymusic.copy(state = "paused"))
                                                                dispatchYMusicControl("pause")
                                                            }
                                                            status.ymusic.title.isNotBlank() -> {
                                                                status = status.copy(ymusic = status.ymusic.copy(state = "playing"))
                                                                dispatchYMusicControl("play")
                                                            }
                                                            status.ymusic.loggedIn -> {
                                                                status = status.copy(ymusic = status.ymusic.copy(state = "loading"))
                                                                dispatchYMusicPlay("wave", null)
                                                            }
                                                            else -> selectedTab = AppTab.INTEGRATIONS
                                                        }
                                                    },
                                                    onPrev = {
                                                        status = status.copy(ymusic = status.ymusic.copy(state = "loading"))
                                                        dispatchYMusicControl("prev")
                                                    },
                                                    onPlayPause = {
                                                        val willPause = status.ymusic.state == "playing"
                                                        status = status.copy(ymusic = status.ymusic.copy(state = if (willPause) "paused" else "playing"))
                                                        dispatchYMusicControl(if (willPause) "pause" else "play")
                                                    },
                                                    onNext = {
                                                        status = status.copy(ymusic = status.ymusic.copy(state = "loading"))
                                                        dispatchYMusicControl("next")
                                                    },
                                                    onSeek = { targetMs ->
                                                        val music = status.ymusic
                                                        if (music.trackId.isNotBlank() && music.isActive) {
                                                            val request = PendingMusicSeek(java.util.UUID.randomUUID().toString(), music.trackId, targetMs, music.seq)
                                                            pendingSeek = request
                                                            client.ymusicSeek(request.targetMs, request.trackId, request.id)
                                                        }
                                                    },
                                                    onPlayWavePreset = { mode, query ->
                                                        status = status.copy(ymusic = status.ymusic.copy(state = "loading"))
                                                        dispatchYMusicPlay(mode, query)
                                                    },
                                                    onPlayRadio = { name, url ->
                                                        dispatchYMusicPlay("radio", url)
                                                        status = status.copy(ymusic = status.ymusic.copy(mode = "radio", title = name, state = "loading"))
                                                    },
                                                    onStopRadio = { dispatchYMusicControl("pause") },
                                                    onOpenVolume = { showVolumeSheet = true },
                                                    onOpenEq = { showEqSheet = true },
                                                    onOpenIntegrations = { selectedTab = AppTab.INTEGRATIONS },
                                                    onOpenTimers = {
                                                        speakerTab = SpeakerTab.TIMERS
                                                        if (isOpenedSpeakerConnected) {
                                                            client.getTimers()
                                                            client.getAlarms(); client.getAlertSounds()
                                                        }
                                                    }
                                                )
                                            }

                                            // Transparent overlaid top bar so the liquid blob flows seamlessly behind it
                                            val glassBtnBg = if (surfaceMode == SurfaceMode.LIGHT) {
                                                Color.White.copy(alpha = 0.72f)
                                            } else {
                                                Color(0x5A12141C)
                                            }
                                            val glassBtnBorder = if (surfaceMode == SurfaceMode.LIGHT) {
                                                Color.Black.copy(alpha = 0.09f)
                                            } else {
                                                Color.White.copy(alpha = 0.14f)
                                            }
                                            // Touch-absorbing dead zone across the top bar so stray taps around the back button never trigger My Wave
                                            Box(
                                                modifier = Modifier
                                                    .fillMaxWidth()
                                                    .align(Alignment.TopCenter)
                                                    .clickable(
                                                        interactionSource = remember { MutableInteractionSource() },
                                                        indication = null,
                                                        onClick = {}
                                                    )
                                                    .statusBarsPadding()
                                                    .padding(start = 8.dp, end = 16.dp, top = 4.dp, bottom = 22.dp)
                                            ) {
                                                // Generous 54.dp invisible hit area around the 38.dp visual back circle
                                                Box(
                                                    modifier = Modifier
                                                        .size(54.dp)
                                                        .align(Alignment.CenterStart)
                                                        .clip(CircleShape)
                                                        .clickable {
                                                            openedSpeakerMac = null
                                                            speakerTab = SpeakerTab.CONTROL
                                                            speakerSettingsPage = SpeakerSettingsPage.ROOT
                                                        },
                                                    contentAlignment = Alignment.Center
                                                ) {
                                                    Surface(
                                                        modifier = Modifier.size(38.dp),
                                                        shape = CircleShape,
                                                        color = glassBtnBg,
                                                        border = BorderStroke(1.dp, glassBtnBorder)
                                                    ) {
                                                        Box(contentAlignment = Alignment.Center) {
                                                            Icon(
                                                                imageVector = Icons.AutoMirrored.Rounded.ArrowBack,
                                                                contentDescription = "Мой дом",
                                                                tint = TypeUI.TextPrimary,
                                                                modifier = Modifier.size(19.dp)
                                                            )
                                                        }
                                                    }
                                                }

                                                Column(
                                                    modifier = Modifier
                                                        .align(Alignment.Center)
                                                        .padding(horizontal = 52.dp),
                                                    horizontalAlignment = Alignment.CenterHorizontally
                                                ) {
                                                    Text(
                                                        text = openedSpeakerTitle,
                                                        color = TypeUI.TextPrimary,
                                                        fontSize = 17.sp,
                                                        fontWeight = FontWeight.Bold,
                                                        maxLines = 1,
                                                        overflow = TextOverflow.Ellipsis
                                                    )
                                                    Row(
                                                        verticalAlignment = Alignment.CenterVertically,
                                                        horizontalArrangement = Arrangement.spacedBy(5.dp)
                                                    ) {
                                                        if (isOpenedSpeakerConnecting) {
                                                            CircularProgressIndicator(
                                                                modifier = Modifier.size(10.dp),
                                                                strokeWidth = 1.5.dp,
                                                                color = palette.accent
                                                            )
                                                        } else {
                                                            Box(
                                                                modifier = Modifier
                                                                    .size(6.dp)
                                                                    .clip(CircleShape)
                                                                    .background(
                                                                        if (isOpenedSpeakerConnected) TypeUI.Success
                                                                        else TypeUI.Destructive.copy(alpha = 0.80f)
                                                                    )
                                                            )
                                                        }
                                                        Text(
                                                            text = when {
                                                                isOpenedSpeakerConnected -> "В сети"
                                                                isOpenedSpeakerConnecting -> "Подключение…"
                                                                else -> "Не в сети"
                                                            },
                                                            color = TypeUI.TextSecondary,
                                                            fontSize = 11.sp,
                                                            maxLines = 1,
                                                            overflow = TextOverflow.Ellipsis
                                                        )
                                                    }
                                                }

                                                if (!isOpenedSpeakerConnected && !isConnecting) {
                                                    Surface(
                                                        onClick = {
                                                            val dev = if (BluetoothAdapter.checkBluetoothAddress(targetMac.uppercase())) runCatching { adapter?.getRemoteDevice(targetMac.uppercase()) }.getOrNull() else null
                                                            if (dev != null) {
                                                                connectingMac = dev.address
                                                                autoConnectState = "trying"
                                                                client.connect(dev)
                                                            } else if (relayConfig.gatewayUrl.startsWith("https://") && relayConfig.deviceId.isNotBlank() && relayConfig.token.isNotBlank()) {
                                                                connectingMac = null
                                                                autoConnectState = "trying"
                                                                client.disconnect(silent = true)
                                                                client.connectRelay(relayConfig.gatewayUrl, relayConfig.deviceId, relayConfig.token)
                                                            } else {
                                                                bondedRefreshSeq++
                                                                showAddSpeakerSheet = true
                                                            }
                                                        },
                                                        modifier = Modifier.align(Alignment.CenterEnd),
                                                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                                                        color = glassBtnBg,
                                                        border = BorderStroke(1.dp, palette.accent.copy(alpha = 0.50f))
                                                    ) {
                                                        Row(
                                                            modifier = Modifier.padding(horizontal = 10.dp, vertical = 7.dp),
                                                            verticalAlignment = Alignment.CenterVertically,
                                                            horizontalArrangement = Arrangement.spacedBy(4.dp)
                                                        ) {
                                                            Icon(
                                                                imageVector = Icons.Rounded.Refresh,
                                                                contentDescription = "Подключить",
                                                                tint = palette.accent,
                                                                modifier = Modifier.size(14.dp)
                                                            )
                                                            Text(
                                                                text = "Войти",
                                                                color = TypeUI.TextPrimary,
                                                                fontSize = 12.sp,
                                                                fontWeight = FontWeight.Medium,
                                                                maxLines = 1
                                                            )
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }

                                    SpeakerTab.TIMERS -> {
                                        LazyColumn(
                                            modifier = Modifier.fillMaxSize().statusBarsPadding().padding(horizontal = 16.dp),
                                            verticalArrangement = Arrangement.spacedBy(14.dp),
                                            contentPadding = PaddingValues(top = 12.dp, bottom = 100.dp)
                                        ) {
                                            item {
                                                AtriSheetHeader(
                                                    title = "Таймеры",
                                                    onBack = { speakerTab = SpeakerTab.CONTROL },
                                                    trailing = if (isOpenedSpeakerConnected) {
                                                        {
                                                            AtriPillButton(
                                                                text = "Обновить",
                                                                accentColor = palette.accent,
                                                                onClick = { client.getTimers(); client.getAlarms(); client.getAlertSounds() }
                                                            )
                                                        }
                                                    } else null
                                                )
                                            }
                                            item {
                                                OfflineGuardBox(
                                                    isOnline = isOpenedSpeakerConnected,
                                                    onOfflineTap = showOfflineSnackbar
                                                ) {
                                                    AtriSurfaceCard(
                                                        containerColor = palette.cardBg,
                                                        contentPadding = PaddingValues(horizontal = 14.dp, vertical = 12.dp)
                                                    ) {
                                                        Row(
                                                            modifier = Modifier.fillMaxWidth(),
                                                            verticalAlignment = Alignment.CenterVertically,
                                                            horizontalArrangement = Arrangement.spacedBy(14.dp)
                                                        ) {
                                                            AtriIconBadge(
                                                                icon = Icons.Rounded.Timer,
                                                                tint = palette.accent,
                                                                size = 40.dp,
                                                                iconSize = 20.dp
                                                            )
                                                            Column(modifier = Modifier.weight(1f)) {
                                                                Text(
                                                                    "Таймеры и будильники",
                                                                    color = TypeUI.TextPrimary,
                                                                    fontSize = 15.sp,
                                                                    fontWeight = FontWeight.SemiBold
                                                                )
                                                                Text(
                                                                    "Активно таймеров: ${timers.size} · Будильников: ${alarms.size}",
                                                                    color = TypeUI.TextSecondary,
                                                                    fontSize = 13.sp
                                                                )
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            item {
                                                OfflineGuardBox(
                                                    isOnline = isOpenedSpeakerConnected,
                                                    onOfflineTap = showOfflineSnackbar
                                                ) {
                                                    TimersAndAlarmsCard(
                                                        timers = timers,
                                                        alarms = alarms,
                                                        onRefresh = { client.getTimers(); client.getAlarms(); client.getAlertSounds() },
                                                        onAddTimer = { secs ->
                                                            val nowSec = System.currentTimeMillis() / 1000L
                                                            val nextId = (timers.maxOfOrNull { it.id } ?: 0) + 1
                                                            timers = timers + TimerItem(id = nextId, fireAt = nowSec + secs, totalSecs = secs, remainingSecs = secs)
                                                            client.setTimer(secs)
                                                        },
                                                        onCancelTimer = { id ->
                                                            timers = if (id == null) emptyList() else timers.filterNot { it.id == id }
                                                            client.cancelTimers(id)
                                                        },
                                                        onAddAlarm = { h, m -> client.setAlarm(h, m, true) },
                                                        onToggleAlarm = { h, m, enabled -> client.setAlarm(h, m, enabled) },
                                                        onCancelAlarm = { id -> client.cancelAlarms(id) },
                                                        alarmSound = alarmSound,
                                                        timerSound = timerSound,
                                                        alertSounds = alertSounds,
                                                        onSelectAlarmSound = { id ->
                                                            alarmSound = id
                                                            client.setAlertSound("alarm", id)
                                                        },
                                                        onSelectTimerSound = { id ->
                                                            timerSound = id
                                                            client.setAlertSound("timer", id)
                                                        },
                                                        onPreviewSound = { id -> client.previewAlertSound(id) },
                                                        showHeader = false
                                                    )
                                                }
                                            }
                                        }
                                    }

                                    SpeakerTab.SETTINGS -> {
                                        AnimatedContent(
                                            targetState = speakerSettingsPage,
                                        transitionSpec = {
                                                val forward = targetState != initialState.parent
                                                val dir = if (forward) 1 else -1
                                                atriSharedAxisX(dir, reducedMotion, slideFraction = 0.14f)
},
                                        label = "speakerSettingsTransition"
                                    ) { curPage ->
                                        if (curPage == SpeakerSettingsPage.INTEGRATIONS) {
                                            RenderIntegrations(onBack = { speakerSettingsPage = SpeakerSettingsPage.ROOT })
                                        } else {
                                        LazyColumn(
                                            modifier = Modifier.fillMaxSize().statusBarsPadding().padding(horizontal = 16.dp),
                                            verticalArrangement = Arrangement.spacedBy(10.dp),
                                            contentPadding = PaddingValues(top = 12.dp, bottom = 100.dp)
                                        ) {
                                            if (curPage == SpeakerSettingsPage.ROOT) {
                                                item {
                                                    AtriSheetHeader(
                                                        title = "Управление станцией",
                                                        onBack = { speakerTab = SpeakerTab.CONTROL }
                                                    )
                                                }
                                                item {
                                                    AtriSectionTitle(
                                                        text = "Подключения и сервисы",
                                                        modifier = Modifier.padding(top = 8.dp, bottom = 2.dp)
                                                    )
                                                }
                                                item {
                                                    AtriSurfaceCard(
                                                        containerColor = palette.cardBg,
                                                        contentPadding = PaddingValues(vertical = 4.dp)
                                                    ) {
                                                        Column(modifier = Modifier.fillMaxWidth()) {
                                                            OfflineGuardBox(
                                                                isOnline = isOpenedSpeakerConnected,
                                                                onOfflineTap = showOfflineSnackbar
                                                            ) {
                                                                AtriSettingsRow(
                                                                    icon = Icons.Rounded.Wifi,
                                                                    title = "Сеть и Bluetooth",
                                                                    subtitle = if (status.wifiConnected) "${status.wifiSsid.ifBlank { "Wi-Fi OK" }} (${status.wifiIp})" else "Wi-Fi, видимость и сопряжение",
                                                                    accentColor = palette.accent,
                                                                    onClick = { speakerSettingsPage = SpeakerSettingsPage.NETWORK }
                                                                )
                                                            }
                                                            HorizontalDivider(color = TypeUI.Hairline, modifier = Modifier.padding(start = 68.dp))
                                                            AtriSettingsRow(
                                                                icon = Icons.Rounded.Extension,
                                                                title = "Интеграции и сервисы",
                                                                subtitle = when {
                                                                    status.ymusic.loggedIn -> "Яндекс Музыка подключена • Spotify (скоро)"
                                                                    accountState.loggedIn -> "AtriOS ID подключён • Музыка"
                                                                    else -> "Яндекс Музыка, Spotify, AtriOS ID"
                                                                },
                                                                accentColor = palette.accent,
                                                                onClick = {
                                                                    speakerSettingsPage = SpeakerSettingsPage.INTEGRATIONS
                                                                    if (connected) client.ymusicStatus()
                                                                    if (accountState.loggedIn) {
                                                                        scope.launch {
                                                                            withContext(Dispatchers.IO) { accountClient.syncVault() }
                                                                                .onSuccess { accountState = it }
                                                                        }
                                                                    }
                                                                }
                                                            )
                                                        }
                                                    }
                                                }
                                                item {
                                                    AtriSectionTitle(
                                                        text = "Станция",
                                                        modifier = Modifier
                                                            .padding(top = 8.dp, bottom = 2.dp)
                                                            .alpha(if (isOpenedSpeakerConnected) 1f else 0.42f)
                                                    )
                                                }
                                                item {
                                                    OfflineGuardBox(
                                                        isOnline = isOpenedSpeakerConnected,
                                                        onOfflineTap = showOfflineSnackbar
                                                    ) {
                                                        AtriSurfaceCard(
                                                            containerColor = palette.cardBg,
                                                            contentPadding = PaddingValues(vertical = 4.dp)
                                                        ) {
                                                            Column(modifier = Modifier.fillMaxWidth()) {
                                                                AtriSettingsRow(
                                                                    icon = Icons.Rounded.GraphicEq,
                                                                    title = "Звук и эквалайзер",
                                                                    subtitle = "Громкость, эквалайзер, качество",
                                                                    accentColor = palette.accent,
                                                                    onClick = { speakerSettingsPage = SpeakerSettingsPage.SOUND }
                                                                )
                                                                HorizontalDivider(color = TypeUI.Hairline, modifier = Modifier.padding(start = 68.dp))
                                                                AtriSettingsRow(
                                                                    icon = Icons.Rounded.LightMode,
                                                                    title = "Экран и кольцо",
                                                                    subtitle = "Индикация на колонке",
                                                                    accentColor = palette.accent,
                                                                    onClick = { speakerSettingsPage = SpeakerSettingsPage.LIGHTING }
                                                                )
                                                                HorizontalDivider(color = TypeUI.Hairline, modifier = Modifier.padding(start = 68.dp))
                                                                AtriSettingsRow(
                                                                    icon = Icons.Rounded.AutoAwesome,
                                                                    title = "Ассистент и плагины",
                                                                    subtitle = if (atriPluginSupport) "Активация и ${atriPlugins.size} модулей" else "Слово активации и службы",
                                                                    accentColor = palette.accent,
                                                                    onClick = {
                                                                        speakerSettingsPage = SpeakerSettingsPage.PLUGINS
                                                                        client.requestAtriPlugins()
                                                                    }
                                                                )
                                                                HorizontalDivider(color = TypeUI.Hairline, modifier = Modifier.padding(start = 68.dp))
                                                                AtriSettingsRow(
                                                                    icon = Icons.Rounded.Home,
                                                                    title = "Комната и имя",
                                                                    subtitle = status.room.orEmpty().ifBlank { "Не указана" },
                                                                    accentColor = palette.accent,
                                                                    onClick = { speakerSettingsPage = SpeakerSettingsPage.ROOM }
                                                                )
                                                            }
                                                        }
                                                    }
                                                }
                                                item {
                                                    AtriSectionTitle(
                                                        text = "Система",
                                                        modifier = Modifier
                                                            .padding(top = 8.dp, bottom = 2.dp)
                                                            .alpha(if (isOpenedSpeakerConnected) 1f else 0.42f)
                                                    )
                                                }
                                                item {
                                                    OfflineGuardBox(
                                                        isOnline = isOpenedSpeakerConnected,
                                                        onOfflineTap = showOfflineSnackbar
                                                    ) {
                                                        AtriSurfaceCard(
                                                            containerColor = palette.cardBg,
                                                            contentPadding = PaddingValues(vertical = 4.dp)
                                                        ) {
                                                            Column(modifier = Modifier.fillMaxWidth()) {
                                                                AtriSettingsRow(
                                                                    icon = Icons.Rounded.Schedule,
                                                                    title = "Регион, время и погода",
                                                                    subtitle = listOfNotNull(
                                                                        status.weather?.city?.takeIf { it.isNotBlank() },
                                                                        status.timezone.takeIf { it.isNotBlank() }
                                                                    ).joinToString(" • ").ifBlank { "Часовой пояс, NTP и город погоды" },
                                                                    accentColor = palette.accent,
                                                                    onClick = { speakerSettingsPage = SpeakerSettingsPage.TIME }
                                                                )
                                                                HorizontalDivider(color = TypeUI.Hairline, modifier = Modifier.padding(start = 68.dp))
                                                                AtriSettingsRow(
                                                                    icon = Icons.Rounded.SystemUpdate,
                                                                    title = "Обновление прошивки (OTA)",
                                                                    subtitle = if (status.fwVersion.isNotBlank()) "Прошивка v${status.fwVersion}" else "Прошивка колонки",
                                                                    accentColor = palette.accent,
                                                                    onClick = {
                                                                        speakerSettingsPage = SpeakerSettingsPage.FIRMWARE_OTA
                                                                        client.otaStatus()
                                                                    }
                                                                )
                                                                HorizontalDivider(color = TypeUI.Hairline, modifier = Modifier.padding(start = 68.dp))
                                                                AtriSettingsRow(
                                                                    icon = SpeakerSettingsPage.ABOUT.icon,
                                                                    title = SpeakerSettingsPage.ABOUT.title,
                                                                    subtitle = listOfNotNull(
                                                                        status.model.takeIf { it.isNotBlank() },
                                                                        status.rev.takeIf { it.isNotBlank() },
                                                                        status.fwVersion.takeIf { it.isNotBlank() }?.let { "v$it" }
                                                                    ).joinToString(" · ").ifBlank { "Модель, ревизия, прошивка" },
                                                                    accentColor = palette.accent,
                                                                    onClick = { speakerSettingsPage = SpeakerSettingsPage.ABOUT }
                                                                )
                                                            }
                                                        }
                                                    }
                                                }
                                                item {
                                                    AtriSectionTitle(
                                                        text = "Действия",
                                                        modifier = Modifier.padding(top = 8.dp, bottom = 2.dp)
                                                    )
                                                }
                                                item {
                                                    Column(modifier = Modifier.fillMaxWidth()) {
                                                        OfflineGuardBox(
                                                            isOnline = isOpenedSpeakerConnected,
                                                            onOfflineTap = showOfflineSnackbar
                                                        ) {
                                                            AtriSettingsRow(
                                                                icon = Icons.Rounded.RestartAlt,
                                                                title = "Перезагрузить колонку",
                                                                subtitle = "Мягкая перезагрузка системы",
                                                                accentColor = palette.accent,
                                                                onClick = { showRebootDialog = true }
                                                            )
                                                        }
                                                        HorizontalDivider(color = TypeUI.Hairline, modifier = Modifier.padding(start = 68.dp))
                                                        AtriSettingsRow(
                                                            icon = Icons.Rounded.LinkOff,
                                                            title = "Удалить колонку из списка",
                                                            subtitle = "Отвязать устройство от приложения",
                                                            isDestructive = true,
                                                            showChevron = false,
                                                            onClick = {
                                                                if (targetMac != "__active__") {
                                                                    savedSpeakers = storage.removeSpeaker(targetMac)
                                                                }
                                                                if (isOpenedSpeakerConnected) {
                                                                    autoConnectState = "manual"
                                                                    connectingMac = null
                                                                    client.disconnect()
                                                                }
                                                                openedSpeakerMac = null
                                                                speakerTab = SpeakerTab.CONTROL
                                                                speakerSettingsPage = SpeakerSettingsPage.ROOT
                                                            }
                                                        )
                                                    }
                                                }
                                            } else {
                                                item {
                                                    Column(
                                                        modifier = Modifier.fillMaxWidth().padding(bottom = 4.dp),
                                                        verticalArrangement = Arrangement.spacedBy(6.dp)
                                                    ) {
                                                        AtriSheetHeader(
                                                            title = curPage.title,
                                                            onBack = { speakerSettingsPage = curPage.parent ?: SpeakerSettingsPage.ROOT }
                                                        )
                                                        if (curPage != SpeakerSettingsPage.SOUND && curPage.subtitle.isNotBlank()) {
                                                            Text(
                                                                text = curPage.subtitle,
                                                                color = TypeUI.TextSecondary,
                                                                fontSize = 14.sp,
                                                                lineHeight = 19.sp
                                                            )
                                                        }
                                                    }
                                                }
                                                fun androidx.compose.foundation.lazy.LazyListScope.guardedItem(
                                                    content: @Composable () -> Unit
                                                ) {
                                                    item {
                                                        OfflineGuardBox(
                                                            isOnline = isOpenedSpeakerConnected,
                                                            onOfflineTap = showOfflineSnackbar
                                                        ) {
                                                            content()
                                                        }
                                                    }
                                                }
                                                when (curPage) {
                                                    SpeakerSettingsPage.NETWORK -> {
                                                        guardedItem {
                                                            WifiCard(
                                                                wifiConnected = status.wifiConnected,
                                                                wifiSsid = status.wifiSsid,
                                                                wifiIp = status.wifiIp,
                                                                canChangeNetwork = activeDevice != null && !client.isRelayActive(),
                                                                onConnectWifi = { ssid, psk -> client.wifiConnect(ssid, psk) }
                                                            )
                                                        }
                                                        guardedItem {
                                                            BluetoothCard(
                                                                status = status,
                                                                onPair = { client.btPair(120) },
                                                                onHide = { client.btHide() }
                                                            )
                                                        }
                                                    }
                                                    SpeakerSettingsPage.ROOM -> {
                                                        guardedItem {
                                                            RoomCard(status.room.orEmpty(), client::setRoom)
                                                        }
                                                    }
                                                    SpeakerSettingsPage.PLUGINS -> {
                                                        guardedItem {
                                                            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                                                                val readyCount = atriPlugins.count { it.enabled && it.running && it.ready && it.lastError.isEmpty() }
                                                                var servicesListExpanded by remember { mutableStateOf(false) }
                                                                AtriActionBannerCard(
                                                                    icon = Icons.Rounded.Extension,
                                                                    title = "Службы Atri",
                                                                    subtitle = if (atriPluginSupport) "Готовы $readyCount из ${atriPlugins.size} · нажмите, чтобы раскрыть" else "Нет соединения с менеджером",
                                                                    accentColor = palette.accent,
                                                                    trailingIcon = if (servicesListExpanded) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                                                                    onClick = {
                                                                        servicesListExpanded = !servicesListExpanded
                                                                        if (servicesListExpanded) client.requestAtriPlugins()
                                                                    }
                                                                )
                                                                AnimatedVisibility(visible = servicesListExpanded) {
                                                                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                                                                when {
                                                                    !atriPluginSupport -> {
                                                                        AtriSurfaceCard(containerColor = palette.cardBg) {
                                                                            AtriSectionTitle(
                                                                                text = "Atri Runtime не найден",
                                                                                subtitle = "Установите прошивку Atri с локальной шиной и менеджером модулей. Исполняемый код поступает только в подписанных OTA-обновлениях."
                                                                            )
                                                                        }
                                                                    }
                                                                    atriPlugins.isEmpty() -> {
                                                                        AtriSurfaceCard(containerColor = palette.cardBg) {
                                                                            AtriSectionTitle(
                                                                                text = "Плагины пока не установлены",
                                                                                subtitle = "Здесь отображаются нативные сервисы Atri: модули активации, VAD, STT, TTS и обработки намерений."
                                                                            )
                                                                        }
                                                                    }
                                                                    else -> atriPlugins.forEach { plugin ->
                                                                        var expanded by remember(plugin.id) {
                                                                            mutableStateOf(false)
                                                                        }
                                                                        val moduleIcon = when {
                                                                            plugin.id.contains("listener") || plugin.capabilities.contains("wake_word") -> Icons.Rounded.Mic
                                                                            plugin.id.contains("persona") || plugin.capabilities.contains("persona") -> Icons.Rounded.AutoAwesome
                                                                            plugin.id.contains("router") || plugin.capabilities.contains("intent") -> Icons.Rounded.Hub
                                                                            plugin.id.contains("tts") || plugin.capabilities.contains("tts") -> Icons.Rounded.RecordVoiceOver
                                                                            else -> Icons.Rounded.Extension
                                                                        }
                                                                        val isHealthy = plugin.enabled && plugin.running && plugin.ready && plugin.lastError.isEmpty()
                                                                        val statusPillText = when {
                                                                            !plugin.enabled -> "Отключён"
                                                                            plugin.lastError.isNotEmpty() -> "Ошибка"
                                                                            !plugin.running -> "Ожидает"
                                                                            !plugin.ready -> "Запуск…"
                                                                            else -> "Работает"
                                                                        }
                                                                        val statusPillColor = when {
                                                                            isHealthy -> TypeUI.Success
                                                                            plugin.lastError.isNotEmpty() -> TypeUI.Destructive
                                                                            plugin.enabled -> TypeUI.Warning
                                                                            else -> TypeUI.TextSecondary
                                                                        }
                                                                        val hasSettings = plugin.settingSchema.isNotEmpty()

                                                                        AtriSurfaceCard(
                                                                            containerColor = palette.cardBg,
                                                                            contentPadding = PaddingValues(16.dp)
                                                                        ) {
                                                                            Column(
                                                                                Modifier.fillMaxWidth(),
                                                                                verticalArrangement = Arrangement.spacedBy(10.dp)
                                                                            ) {
                                                                                Row(
                                                                                    modifier = Modifier
                                                                                        .fillMaxWidth()
                                                                                        .let { m -> if (hasSettings) m.clickable { expanded = !expanded } else m },
                                                                                    verticalAlignment = Alignment.CenterVertically,
                                                                                    horizontalArrangement = Arrangement.spacedBy(12.dp)
                                                                                ) {
                                                                                    AtriIconBadge(
                                                                                        icon = moduleIcon,
                                                                                        tint = if (plugin.enabled) palette.accent else TypeUI.TextSecondary,
                                                                                        size = 40.dp,
                                                                                        iconSize = 20.dp
                                                                                    )
                                                                                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                                                                                        Text(
                                                                                            when {
                                                                                                plugin.id.contains("listener") -> "Голос и активация"
                                                                                                plugin.id.contains("router") -> "Команды и сценарии"
                                                                                                plugin.id.contains("persona") -> "Интеллект и диалог"
                                                                                                plugin.id.contains("tts") -> "Озвучка и эмоции"
                                                                                                else -> plugin.name
                                                                                            },
                                                                                            color = TypeUI.TextPrimary,
                                                                                            fontWeight = FontWeight.SemiBold,
                                                                                            fontSize = 15.sp,
                                                                                            maxLines = 2,
                                                                                            overflow = TextOverflow.Ellipsis
                                                                                        )
                                                                                        Row(
                                                                                            verticalAlignment = Alignment.CenterVertically,
                                                                                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                                                                                        ) {
                                                                                            Surface(
                                                                                                shape = RoundedCornerShape(TypeUI.RadiusPill),
                                                                                                color = statusPillColor.copy(alpha = 0.14f)
                                                                                            ) {
                                                                                                Text(
                                                                                                    text = statusPillText,
                                                                                                    color = statusPillColor,
                                                                                                    fontSize = 11.sp,
                                                                                                    fontWeight = FontWeight.SemiBold,
                                                                                                    modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp)
                                                                                                )
                                                                                            }
                                                                                            Text(
                                                                                                text = "v${plugin.version}" + if (plugin.restarts > 0) " · ↻${plugin.restarts}" else "",
                                                                                                color = TypeUI.TextSecondary,
                                                                                                fontSize = 11.sp
                                                                                            )
                                                                                        }
                                                                                    }
                                                                                    AtriSwitch(
                                                                                        checked = plugin.enabled,
                                                                                        onCheckedChange = { client.setAtriPlugin(plugin.id, it) },
                                                                                        enabled = true,
                                                                                        accentColor = palette.accent
                                                                                    )
                                                                                }

                                                                                if (plugin.lastError.isNotEmpty()) {
                                                                                    Surface(
                                                                                        shape = RoundedCornerShape(12.dp),
                                                                                        color = TypeUI.Destructive.copy(alpha = 0.12f),
                                                                                        modifier = Modifier.fillMaxWidth()
                                                                                    ) {
                                                                                        Text(
                                                                                            "Ошибка: ${plugin.lastError}",
                                                                                            color = TypeUI.Destructive,
                                                                                            fontSize = 12.sp,
                                                                                            modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp)
                                                                                        )
                                                                                    }
                                                                                }

                                                                                if (hasSettings) {
                                                                                    Row(
                                                                                        modifier = Modifier
                                                                                            .fillMaxWidth()
                                                                                            .clip(RoundedCornerShape(10.dp))
                                                                                            .clickable { expanded = !expanded }
                                                                                            .padding(vertical = 4.dp),
                                                                                        verticalAlignment = Alignment.CenterVertically,
                                                                                        horizontalArrangement = Arrangement.SpaceBetween
                                                                                    ) {
                                                                                        Text(
                                                                                            text = if (expanded) "Скрыть настройки" else "Настройки модуля (${plugin.settingSchema.size})",
                                                                                            color = palette.accent,
                                                                                            fontSize = 13.sp,
                                                                                            fontWeight = FontWeight.Medium
                                                                                        )
                                                                                        Icon(
                                                                                            imageVector = if (expanded) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                                                                                            contentDescription = null,
                                                                                            tint = palette.accent,
                                                                                            modifier = Modifier.size(18.dp)
                                                                                        )
                                                                                    }

                                                                                    AnimatedVisibility(
                                                                                        visible = expanded,
                                                                                        enter = atriExpandIn(reducedMotion),
                                                                                        exit = atriExpandOut(reducedMotion)
                                                                                    ) {
                                                                                        Column(
                                                                                            modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
                                                                                            verticalArrangement = Arrangement.spacedBy(12.dp)
                                                                                        ) {
                                                                                            HorizontalDivider(color = TypeUI.Hairline)
                                                                                            plugin.settingSchema.forEach { setting ->
                                                                                                AtriPluginSetting(
                                                                                                    plugin = plugin,
                                                                                                    setting = setting,
                                                                                                    enabled = plugin.enabled,
                                                                                                    accentColor = palette.accent,
                                                                                                    onChange = { value -> client.setAtriPluginSetting(plugin.id, setting.key, value) }
                                                                                                )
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
                                                                // Moved from Integrations: AI Provider / Gemini Live API + Skills & Relationships
                                                                var aiCardExpanded by remember { mutableStateOf(false) }
                                                                var geminiLiveEnabled by remember { mutableStateOf(false) }
                                                                var geminiKeyInput by remember { mutableStateOf("") }
                                                                AtriSurfaceCard(
                                                                    modifier = Modifier
                                                                        .fillMaxWidth()
                                                                        .clickable { aiCardExpanded = !aiCardExpanded },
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
                                                                                text = "ИИ-провайдер и Gemini Live",
                                                                                color = TypeUI.TextPrimary,
                                                                                fontSize = 15.sp,
                                                                                fontWeight = FontWeight.SemiBold
                                                                            )
                                                                            Text(
                                                                                text = if (geminiLiveEnabled && geminiKeyInput.isNotBlank()) {
                                                                                    "Gemini Live включён · Aoede"
                                                                                } else {
                                                                                    "API-ключ, Gemini Live, выбор провайдера"
                                                                                },
                                                                                color = TypeUI.TextSecondary,
                                                                                fontSize = 12.sp
                                                                            )
                                                                        }
                                                                        Text(
                                                                            text = if (aiCardExpanded) "Скрыть" else "Настроить",
                                                                            color = palette.accent,
                                                                            fontSize = 13.sp,
                                                                            fontWeight = FontWeight.Medium
                                                                        )
                                                                    }
                                                                }
                                                                AnimatedVisibility(visible = aiCardExpanded) {
                                                                    AtriSurfaceCard(
                                                                        containerColor = palette.cardBg,
                                                                        contentPadding = PaddingValues(16.dp)
                                                                    ) {
                                                                        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                                                                            OutlinedTextField(
                                                                                value = geminiKeyInput,
                                                                                onValueChange = { geminiKeyInput = it },
                                                                                label = { Text("Gemini API Key (AI Studio)") },
                                                                                singleLine = true,
                                                                                modifier = Modifier.fillMaxWidth()
                                                                            )
                                                                            Text(
                                                                                text = "Модель: gemini-2.5-flash-native-audio-preview · голос Aoede",
                                                                                color = TypeUI.TextSecondary,
                                                                                fontSize = 12.sp
                                                                            )
                                                                            Row(
                                                                                modifier = Modifier.fillMaxWidth(),
                                                                                horizontalArrangement = Arrangement.SpaceBetween,
                                                                                verticalAlignment = Alignment.CenterVertically
                                                                            ) {
                                                                                Text("Включить Gemini Live", color = TypeUI.TextPrimary, fontSize = 14.sp)
                                                                                Switch(
                                                                                    checked = geminiLiveEnabled,
                                                                                    onCheckedChange = { geminiLiveEnabled = it }
                                                                                )
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                                SkillsAndRelationsSection(palette = palette)
                                                                var atriCmdExpanded by remember { mutableStateOf(false) }
                                                                AtriSurfaceCard(
                                                                    modifier = Modifier
                                                                        .fillMaxWidth()
                                                                        .clickable { atriCmdExpanded = !atriCmdExpanded },
                                                                    containerColor = palette.cardBg,
                                                                    contentPadding = PaddingValues(14.dp)
                                                                ) {
                                                                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                                                        Row(
                                                                            modifier = Modifier.fillMaxWidth(),
                                                                            verticalAlignment = Alignment.CenterVertically,
                                                                            horizontalArrangement = Arrangement.spacedBy(12.dp)
                                                                        ) {
                                                                            AtriIconBadge(
                                                                                icon = Icons.Rounded.Terminal,
                                                                                tint = palette.accent,
                                                                                containerColor = palette.accent.copy(alpha = 0.14f),
                                                                                size = 36.dp,
                                                                                iconSize = 18.dp
                                                                            )
                                                                            Column(modifier = Modifier.weight(1f)) {
                                                                                Text("Атри Команд", color = TypeUI.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                                                                                Text("Голосовые команды и сценарии", color = TypeUI.TextSecondary, fontSize = 12.sp)
                                                                            }
                                                                            Icon(
                                                                                imageVector = if (atriCmdExpanded) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                                                                                contentDescription = null,
                                                                                tint = TypeUI.TextSecondary
                                                                            )
                                                                        }
                                                                        AnimatedVisibility(visible = atriCmdExpanded) {
                                                                            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                                                                HorizontalDivider(color = TypeUI.Hairline)
                                                                                Text(
                                                                                    "• «Атри, включи радио Европа Плюс» / «102 FM»\n" +
                                                                                        "• «Атри, включи мою волну» / «лайковую» / «энергичную»\n" +
                                                                                        "• «Атри, поставь лайк» / «дизлайк» / «повтори трек»\n" +
                                                                                        "• «Атри, пауза» / «продолжи» / «далее» / «назад»\n" +
                                                                                        "• «Атри, громкость 40» / «тише» / «громче»\n" +
                                                                                        "• «Атри, поставь будильник на 7:30» / «таймер на 5 минут»",
                                                                                    color = TypeUI.TextSecondary,
                                                                                    fontSize = 12.5.sp,
                                                                                    lineHeight = 18.sp
                                                                                )
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                                Text(
                                                                    "Каждый модуль показывает готовность и ошибку запуска. Настройки берутся из манифеста; новые версии и плагины устанавливаются только подписанным OTA-пакетом.",
                                                                    color = TypeUI.TextSecondary,
                                                                    fontSize = 12.sp,
                                                                    lineHeight = 17.sp
                                                                )
                                                            }
                                                        }
                                                    }
                                                    SpeakerSettingsPage.SOUND -> {
                                                        guardedItem {
                                                            Column(modifier = Modifier.fillMaxWidth()) {
                                                                AtriSettingsRow(
                                                                    icon = Icons.Rounded.GraphicEq,
                                                                    title = "Громкость",
                                                                    subtitle = "${status.volume}%",
                                                                    accentColor = palette.accent,
                                                                    onClick = { showVolumeSheet = true }
                                                                )
                                                                HorizontalDivider(color = TypeUI.Hairline, modifier = Modifier.padding(start = 68.dp))
                                                                AtriSettingsRow(
                                                                    icon = Icons.Rounded.Equalizer,
                                                                    title = "Эквалайзер",
                                                                    subtitle = "Пресеты и пять полос",
                                                                    accentColor = palette.accent,
                                                                    onClick = { showEqSheet = true }
                                                                )
                                                                HorizontalDivider(color = TypeUI.Hairline, modifier = Modifier.padding(start = 68.dp))
                                                                AtriSettingsRow(
                                                                    icon = SpeakerSettingsPage.QUALITY.icon,
                                                                    title = SpeakerSettingsPage.QUALITY.title,
                                                                    subtitle = SpeakerSettingsPage.QUALITY.subtitle,
                                                                    accentColor = palette.accent,
                                                                    onClick = { speakerSettingsPage = SpeakerSettingsPage.QUALITY }
                                                                )
                                                            }
                                                        }
                                                    }
                                                    SpeakerSettingsPage.QUALITY -> {
                                                        guardedItem {
                                                            MusicQualityCard(status.musicQuality, client::setMusicQuality)
                                                        }
                                                    }
                                                    SpeakerSettingsPage.LIGHTING -> {
                                                        guardedItem {
                                                            LedAndScreenCard(
                                                                capabilities = status.capabilities,
                                                                currentScreenMode = status.screenMode,
                                                                currentRingMode = status.ringMode,
                                                                onSetScreen = { mode, st, txt -> client.setScreen(mode, st, txt) },
                                                                onSetRing = { mode -> status = status.copy(ringMode = mode); client.setRing(mode) }
                                                            )
                                                        }
                                                    }
                                                    SpeakerSettingsPage.TIME -> {
                                                        guardedItem {
                                                            TimeAndTimezoneCard(
                                                                localTime = status.localTime,
                                                                timezone = status.timezone,
                                                                onSyncNtp = { client.ntpSync() },
                                                                onSetTimezone = { tz -> client.setTimezone(tz) }
                                                            )
                                                        }
                                                        guardedItem {
                                                            WeatherCard(
                                                                settings = status.weather,
                                                                forecast = weatherForecast,
                                                                onSave = { weatherForecast = ""; client.setWeather(it) },
                                                                onForecast = { weatherForecast = ""; client.getWeather() }
                                                            )
                                                        }
                                                    }
                                                    SpeakerSettingsPage.FIRMWARE_OTA -> {
                                                        guardedItem {
                                                            FirmwareOtaCard(
                                                                fwVersion = status.fwVersion,
                                                                ota = status.ota,
                                                                palette = palette,
                                                                onCheckOta = { client.otaCheck() },
                                                                onRefreshOtaStatus = { client.otaStatus() },
                                                                onApplyOta = { reboot -> client.otaApply(reboot) },
                                                                onRollbackOta = { reboot -> client.otaRollback(reboot) },
                                                                onRebootNow = { showRebootDialog = true }
                                                            )
                                                        }
                                                    }
                                                    SpeakerSettingsPage.ABOUT -> {
                                                        guardedItem {
                                                            AtriSurfaceCard(
                                                                containerColor = palette.cardBg,
                                                                contentPadding = PaddingValues(16.dp)
                                                            ) {
                                                                Column(
                                                                    modifier = Modifier.fillMaxWidth(),
                                                                    verticalArrangement = Arrangement.spacedBy(12.dp)
                                                                ) {
                                                                    Surface(
                                                                        modifier = Modifier.fillMaxWidth(),
                                                                        shape = RoundedCornerShape(20.dp),
                                                                        color = palette.accent.copy(alpha = 0.10f),
                                                                        border = BorderStroke(1.dp, palette.accent.copy(alpha = 0.24f))
                                                                    ) {
                                                                        Row(
                                                                            modifier = Modifier
                                                                                .fillMaxWidth()
                                                                                .padding(16.dp),
                                                                            verticalAlignment = Alignment.CenterVertically,
                                                                            horizontalArrangement = Arrangement.spacedBy(14.dp)
                                                                        ) {
                                                                            Surface(
                                                                                modifier = Modifier.size(60.dp),
                                                                                shape = RoundedCornerShape(18.dp),
                                                                                color = palette.accent.copy(alpha = 0.16f),
                                                                                border = BorderStroke(1.dp, palette.accent.copy(alpha = 0.28f))
                                                                            ) {
                                                                                Box(contentAlignment = Alignment.Center) {
                                                                                    Icon(
                                                                                        imageVector = SpeakerSettingsPage.ABOUT.icon,
                                                                                        contentDescription = null,
                                                                                        tint = palette.accent,
                                                                                        modifier = Modifier.size(29.dp)
                                                                                    )
                                                                                }
                                                                            }
                                                                            Column(
                                                                                modifier = Modifier.weight(1f),
                                                                                verticalArrangement = Arrangement.spacedBy(4.dp)
                                                                            ) {
                                                                                Text(
                                                                                    text = status.model.ifBlank { "AtriOS Speaker" },
                                                                                    color = TypeUI.TextPrimary,
                                                                                    fontWeight = FontWeight.Bold,
                                                                                    fontSize = 20.sp,
                                                                                    letterSpacing = (-0.25).sp,
                                                                                    maxLines = 1,
                                                                                    overflow = TextOverflow.Ellipsis
                                                                                )
                                                                                Text(
                                                                                    text = listOfNotNull(
                                                                                        status.codename.takeIf { it.isNotBlank() },
                                                                                        status.rev.takeIf { it.isNotBlank() },
                                                                                        status.soc.substringBefore("(").trim().takeIf { it.isNotBlank() }
                                                                                    ).joinToString(" · ").ifBlank { "Подробные сведения о колонке" },
                                                                                    color = TypeUI.TextSecondary,
                                                                                    fontSize = 12.sp,
                                                                                    maxLines = 2,
                                                                                    overflow = TextOverflow.Ellipsis
                                                                                )
                                                                            }
                                                                            Surface(
                                                                                shape = RoundedCornerShape(TypeUI.RadiusPill),
                                                                                color = if (isOpenedSpeakerConnected) {
                                                                                    TypeUI.Success.copy(alpha = 0.15f)
                                                                                } else {
                                                                                    TypeUI.TextSecondary.copy(alpha = 0.12f)
                                                                                },
                                                                                border = BorderStroke(
                                                                                    1.dp,
                                                                                    if (isOpenedSpeakerConnected) TypeUI.Success.copy(alpha = 0.24f) else TypeUI.Hairline
                                                                                )
                                                                            ) {
                                                                                Text(
                                                                                    text = if (isOpenedSpeakerConnected) "В сети" else "Не в сети",
                                                                                    color = if (isOpenedSpeakerConnected) TypeUI.Success else TypeUI.TextSecondary,
                                                                                    fontSize = 11.sp,
                                                                                    fontWeight = FontWeight.SemiBold,
                                                                                    modifier = Modifier.padding(horizontal = 10.dp, vertical = 5.dp)
                                                                                )
                                                                            }
                                                                        }
                                                                    }

                                                                    Row(
                                                                        modifier = Modifier.fillMaxWidth(),
                                                                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                                                                    ) {
                                                                        DeviceFactTile(
                                                                            label = "Модель",
                                                                            value = status.model.ifBlank { "—" },
                                                                            icon = Icons.Rounded.Speaker,
                                                                            accentColor = palette.accent,
                                                                            modifier = Modifier.weight(1f)
                                                                        )
                                                                        DeviceFactTile(
                                                                            label = "Ревизия",
                                                                            value = status.rev.ifBlank { "—" },
                                                                            icon = Icons.Rounded.Memory,
                                                                            accentColor = palette.accent,
                                                                            modifier = Modifier.weight(1f)
                                                                        )
                                                                    }

                                                                    AtriSurfaceCard(
                                                                        containerColor = palette.cardHighBg,
                                                                        contentPadding = PaddingValues(horizontal = 14.dp, vertical = 4.dp)
                                                                    ) {
                                                                        DeviceInfoRow("Кодовое имя", status.codename.ifBlank { "—" })
                                                                        HorizontalDivider(color = TypeUI.Hairline)
                                                                        DeviceInfoRow("Платформа (SoC)", status.soc.substringBefore("(").trim().ifBlank { "—" })
                                                                        HorizontalDivider(color = TypeUI.Hairline)
                                                                        DeviceInfoRow("Прошивка", if (status.fwVersion.isNotBlank()) "v${status.fwVersion}" else "—")
                                                                        if (relayConfig.deviceId.isNotBlank()) {
                                                                            HorizontalDivider(color = TypeUI.Hairline)
                                                                            DeviceInfoRow("Device ID", relayConfig.deviceId)
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                        guardedItem {
                                                            AtriSettingsRow(
                                                                icon = SpeakerSettingsPage.DEBUG.icon,
                                                                title = SpeakerSettingsPage.DEBUG.title,
                                                                subtitle = SpeakerSettingsPage.DEBUG.subtitle,
                                                                accentColor = palette.accent,
                                                                onClick = { speakerSettingsPage = SpeakerSettingsPage.DEBUG }
                                                            )
                                                        }
                                                    }
                                                    SpeakerSettingsPage.DEBUG -> {
                                                        item {
                                                            var gwInput by remember(relayConfig.gatewayUrl) { mutableStateOf(relayConfig.gatewayUrl) }
                                                            var didInput by remember(relayConfig.deviceId) { mutableStateOf(relayConfig.deviceId) }
                                                            var tokInput by remember(relayConfig.token) { mutableStateOf(relayConfig.token) }
                                                            AtriSurfaceCard(
                                                                containerColor = palette.cardBg,
                                                                contentPadding = PaddingValues(16.dp)
                                                            ) {
                                                                Column(
                                                                    modifier = Modifier.fillMaxWidth(),
                                                                    verticalArrangement = Arrangement.spacedBy(12.dp)
                                                                ) {
                                                                    DiagnosticCardHeader(
                                                                        icon = Icons.Rounded.CloudSync,
                                                                        title = "Удалённый Relay",
                                                                        subtitle = "Настраивается автоматически. Ручной ввод — только для диагностики.",
                                                                        accentColor = palette.accent,
                                                                        badge = if (client.isRelayActive()) "TLS" else "BT"
                                                                    )
                                                                    OutlinedTextField(
                                                                        value = gwInput,
                                                                        onValueChange = { gwInput = it },
                                                                        label = { Text("HTTPS шлюз") },
                                                                        placeholder = { Text("https://ai.leftymods.tech") },
                                                                        singleLine = true,
                                                                        modifier = Modifier.fillMaxWidth().heightIn(min = 54.dp),
                                                                        shape = RoundedCornerShape(14.dp)
                                                                    )
                                                                    OutlinedTextField(
                                                                        value = didInput,
                                                                        onValueChange = { didInput = it },
                                                                        label = { Text("Device ID") },
                                                                        singleLine = true,
                                                                        modifier = Modifier.fillMaxWidth().heightIn(min = 54.dp),
                                                                        shape = RoundedCornerShape(14.dp)
                                                                    )
                                                                    OutlinedTextField(
                                                                        value = tokInput,
                                                                        onValueChange = { tokInput = it },
                                                                        label = { Text("Bearer токен") },
                                                                        singleLine = true,
                                                                        visualTransformation = PasswordVisualTransformation(),
                                                                        modifier = Modifier.fillMaxWidth().heightIn(min = 54.dp),
                                                                        shape = RoundedCornerShape(14.dp)
                                                                    )
                                                                    Button(
                                                                        onClick = {
                                                                            val cfg = RelayConfig(gwInput.trim(), didInput.trim(), tokInput.trim())
                                                                            relayConfig = cfg
                                                                            val persisted = storage.saveRelayConfig(cfg)
                                                                            connectingMac = null
                                                                            autoConnectState = "trying"
                                                                            client.connectRelay(cfg.gatewayUrl, cfg.deviceId, cfg.token)
                                                                            scope.launch {
                                                                                snackbarHostState.showSnackbar(
                                                                                    if (persisted) "Relay сохранён, подключаемся..."
                                                                                    else "Relay применён, но токен не сохранился в Keystore — после перезапуска потребуется ввести заново"
                                                                                )
                                                                            }
                                                                        },
                                                                        enabled = gwInput.trim().startsWith("https://") && didInput.isNotBlank() && tokInput.isNotBlank(),
                                                                        modifier = Modifier.fillMaxWidth().height(52.dp),
                                                                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                                                                        colors = ButtonDefaults.buttonColors(containerColor = palette.accent, contentColor = palette.onAccent)
                                                                    ) {
                                                                        Text("Сохранить и подключиться", fontWeight = FontWeight.Bold)
                                                                    }
                                                                }
                                                            }
                                                        }
                                                        guardedItem {
                                                            val canUseTerminal = activeDevice != null && !client.isRelayActive()
                                                            var debugSection by rememberSaveable { mutableStateOf("ALL") }
                                                            var logFilter by rememberSaveable { mutableStateOf("ALL") }
                                                            val clipboard = androidx.compose.ui.platform.LocalClipboardManager.current
                                                            var logRev by remember { mutableIntStateOf(DebugLogStore.version) }
                                                            DisposableEffect(Unit) {
                                                                DebugLogStore.onChanged = { logRev = DebugLogStore.version }
                                                                onDispose { DebugLogStore.onChanged = null }
                                                            }
                                                            val filteredLogs = remember(logRev, logFilter) {
                                                                DebugLogStore.entries.filter { entry ->
                                                                    when (logFilter) {
                                                                        "ERR" -> entry.level == "ERR" || entry.level == "WARN"
                                                                        "RELAY" -> entry.tag == "RELAY" || entry.tag == "OFFLOAD"
                                                                        "BT" -> entry.tag == "BT"
                                                                        "YM" -> entry.tag == "DIRECT_YM" || entry.message.contains("ymusic", ignoreCase = true)
                                                                        "E2EE" -> entry.tag == "E2EE"
                                                                        else -> true
                                                                    }
                                                                }.take(120)
                                                            }
                                                            val errorsCount = remember(logRev) { DebugLogStore.errorCount.get() }
                                                            val requestsCount = remember(logRev) { DebugLogStore.totalRequests.get() }
                                                            val retriesCount = remember(logRev) { DebugLogStore.retryCount.get() }

                                                            Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
                                                                val secChips = listOf(
                                                                    "ALL" to "Все",
                                                                    "DIAG" to "Диагностика",
                                                                    "LOGS" to "Логи (${DebugLogStore.entries.size})",
                                                                    "E2EE" to "Терминал",
                                                                    "HW" to "Тест звука"
                                                                ).filter { (id, _) -> id != "E2EE" || canUseTerminal }
                                                                LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                                                    items(secChips.size) { i ->
                                                                        val (id, label) = secChips[i]
                                                                        FilterChip(
                                                                            selected = debugSection == id,
                                                                            onClick = { debugSection = id },
                                                                            label = { Text(label, fontSize = 12.sp) }
                                                                        )
                                                                    }
                                                                }

                                                                AnimatedVisibility(
    visible = debugSection == "ALL" || debugSection == "DIAG",
    enter = atriExpandIn(reducedMotion),
    exit = atriExpandOut(reducedMotion)
) {
                                                                    AtriSurfaceCard(containerColor = palette.cardBg, contentPadding = PaddingValues(16.dp)) {
                                                                        Column(
                                                                            modifier = Modifier.fillMaxWidth(),
                                                                            verticalArrangement = Arrangement.spacedBy(12.dp)
                                                                        ) {
                                                                            Row(
                                                                                modifier = Modifier.fillMaxWidth(),
                                                                                horizontalArrangement = Arrangement.SpaceBetween,
                                                                                verticalAlignment = Alignment.CenterVertically
                                                                            ) {
                                                                                DiagnosticCardHeader(
                                                                                    icon = Icons.Rounded.Insights,
                                                                                    title = "Соединение и телеметрия",
                                                                                    subtitle = if (client.isRelayActive()) "Защищённый удалённый транспорт" else "Bluetooth RFCOMM",
                                                                                    accentColor = palette.accent,
                                                                                    badge = if (client.isRelayActive()) "TLS Relay" else "BT RFCOMM",
                                                                                    modifier = Modifier.weight(1f)
                                                                                )
                                                                            }
                                                                            Row(
                                                                                modifier = Modifier.fillMaxWidth(),
                                                                                horizontalArrangement = Arrangement.spacedBy(8.dp)
                                                                            ) {
                                                                                DeviceFactTile(
                                                                                    label = "Задержка",
                                                                                    value = "${DebugLogStore.lastLatencyMs} мс",
                                                                                    icon = Icons.Rounded.Timer,
                                                                                    accentColor = palette.accent,
                                                                                    modifier = Modifier.weight(1f)
                                                                                )
                                                                                DeviceFactTile(
                                                                                    label = "Средняя",
                                                                                    value = "${DebugLogStore.avgLatencyMs} мс",
                                                                                    icon = Icons.Rounded.Speed,
                                                                                    accentColor = palette.accent,
                                                                                    modifier = Modifier.weight(1f)
                                                                                )
                                                                            }
                                                                            AtriSurfaceCard(
                                                                                containerColor = palette.cardHighBg,
                                                                                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 4.dp)
                                                                            ) {
                                                                                DeviceInfoRow("Средняя задержка", "${DebugLogStore.avgLatencyMs} мс")
                                                                                HorizontalDivider(color = TypeUI.Hairline)
                                                                                DeviceInfoRow("Запросы", requestsCount.toString())
                                                                                HorizontalDivider(color = TypeUI.Hairline)
                                                                                DeviceInfoRow("Повторы", retriesCount.toString())
                                                                                HorizontalDivider(color = TypeUI.Hairline)
                                                                                DeviceInfoRow("Ошибки", errorsCount.toString())
                                                                                HorizontalDivider(color = TypeUI.Hairline)
                                                                                DeviceInfoRow("Кэш Яндекс Музыки", "Сфер: ${ymOrbs.size} · ${if (ymCollection.loaded) "${ymCollection.likesCount} л." else "—"}")
                                                                                HorizontalDivider(color = TypeUI.Hairline)
                                                                                DeviceInfoRow("VQE / AEC", if (status.vqe.refActive) "ERLE %.1f дБ · SNR %.1f дБ · MIC #%d".format(status.vqe.erleDb, status.vqe.snrDb, status.vqe.bestMic) else "Ожидание опорного сигнала")
                                                                                val vqe = status.vqe
                                                                                vqe.noiseSuppression?.let { ns ->
                                                                                    val mode = if (vqe.sampleAgeMs != null && vqe.sampleAgeMs > 5000) {
                                                                                        "Нет свежих данных"
                                                                                    } else if (ns.active) "Активен" else ns.mode
                                                                                    HorizontalDivider(color = TypeUI.Hairline)
                                                                                    DeviceInfoRow("Шумодав (VQE / DSP)", mode)
                                                                                    HorizontalDivider(color = TypeUI.Hairline)
                                                                                    DeviceInfoRow("Обработка", "%.1f мс в среднем · %.1f мс макс.".format(ns.averageMs, ns.peakMs))
                                                                                    HorizontalDivider(color = TypeUI.Hairline)
                                                                                    DeviceInfoRow("Блоки с превышением 16 мс", "${ns.deadlineMisses} из ${ns.hops}")
                                                                                }
                                                                                HorizontalDivider(color = TypeUI.Hairline)
                                                                                DeviceInfoRow("Задержка VQE / Barge-In", "${status.vqe.lagMs} мс · ${if (status.vqe.bargeIn) "Речь" else "Готово"}")
                                                                            }
                                                                        }
                                                                    }
                                                                    TelemetryCard(status = status)
                                                                }

                                                                AnimatedVisibility(
    visible = debugSection == "ALL" || debugSection == "LOGS",
    enter = atriExpandIn(reducedMotion),
    exit = atriExpandOut(reducedMotion)
) {
                                                                    AtriSurfaceCard(containerColor = palette.cardBg, contentPadding = PaddingValues(16.dp)) {
                                                                        Column(
                                                                            modifier = Modifier.fillMaxWidth(),
                                                                            verticalArrangement = Arrangement.spacedBy(12.dp)
                                                                        ) {
                                                                            Row(
                                                                                modifier = Modifier.fillMaxWidth(),
                                                                                horizontalArrangement = Arrangement.SpaceBetween,
                                                                                verticalAlignment = Alignment.CenterVertically
                                                                            ) {
                                                                                DiagnosticCardHeader(
                                                                                    icon = Icons.Rounded.ReceiptLong,
                                                                                    title = "Логи диагностики",
                                                                                    subtitle = "Показано: ${filteredLogs.size} из ${DebugLogStore.entries.size}",
                                                                                    accentColor = palette.accent,
                                                                                    modifier = Modifier.weight(1f)
                                                                                )
                                                                                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                                                                    IconButton(
                                                                                        onClick = {
                                                                                            clipboard.setText(androidx.compose.ui.text.AnnotatedString(DebugLogStore.dumpText()))
                                                                                            scope.launch { snackbarHostState.showSnackbar("Логи скопированы") }
                                                                                        },
                                                                                        modifier = Modifier.size(48.dp).clip(CircleShape).background(palette.cardHighBg)
                                                                                    ) {
                                                                                        Icon(Icons.Rounded.ContentCopy, contentDescription = "Копировать", tint = TypeUI.TextPrimary, modifier = Modifier.size(19.dp))
                                                                                    }
                                                                                    IconButton(
                                                                                        onClick = { DebugLogStore.clear() },
                                                                                        modifier = Modifier.size(48.dp).clip(CircleShape).background(palette.cardHighBg)
                                                                                    ) {
                                                                                        Icon(Icons.Rounded.DeleteOutline, contentDescription = "Очистить", tint = TypeUI.Destructive, modifier = Modifier.size(19.dp))
                                                                                    }
                                                                                }
                                                                            }
                                                                            LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                                                                val filters = listOf("ALL" to "ALL", "ERR" to "ERR/WARN", "RELAY" to "RELAY", "BT" to "BT", "YM" to "YM", "E2EE" to "E2EE")
                                                                                items(filters.size) { i ->
                                                                                    val (fid, flabel) = filters[i]
                                                                                    FilterChip(
                                                                                        selected = logFilter == fid,
                                                                                        onClick = { logFilter = fid },
                                                                                        label = { Text(flabel, fontSize = 11.sp) }
                                                                                    )
                                                                                }
                                                                            }
                                                                            if (filteredLogs.isEmpty()) {
                                                                                Surface(
                                                                                    modifier = Modifier.fillMaxWidth(),
                                                                                    shape = RoundedCornerShape(14.dp),
                                                                                    color = palette.cardHighBg
                                                                                ) {
                                                                                    Text(
                                                                                        text = "Нет записей для фильтра «$logFilter».",
                                                                                        color = TypeUI.TextSecondary,
                                                                                        fontSize = 12.sp,
                                                                                        modifier = Modifier.padding(14.dp)
                                                                                    )
                                                                                }
                                                                            } else {
                                                                                Column(
                                                                                    modifier = Modifier
                                                                                        .fillMaxWidth()
                                                                                        .heightIn(max = 280.dp)
                                                                                        .clip(RoundedCornerShape(14.dp))
                                                                                        .background(Color(0xFF0A0A0E))
                                                                                        .verticalScroll(rememberScrollState())
                                                                                        .padding(12.dp),
                                                                                    verticalArrangement = Arrangement.spacedBy(4.dp)
                                                                                ) {
                                                                                    filteredLogs.forEach { entry ->
                                                                                        val col = when (entry.level) {
                                                                                            "ERR" -> Color(0xFFFF5C77)
                                                                                            "WARN" -> Color(0xFFFFC845)
                                                                                            "OK" -> if (entry.tag == "OFFLOAD") Color(0xFF4DD0E1) else Color(0xFF69F0AE)
                                                                                            else -> Color(0xFFB8B8C4)
                                                                                        }
                                                                                        Surface(
                                                                                            modifier = Modifier.fillMaxWidth(),
                                                                                            shape = RoundedCornerShape(8.dp),
                                                                                            color = Color.White.copy(alpha = 0.025f)
                                                                                        ) {
                                                                                            Text(
                                                                                                text = "${entry.time} [${entry.level}/${entry.tag}] ${entry.message}",
                                                                                                color = col,
                                                                                                fontSize = 11.sp,
                                                                                                lineHeight = 15.sp,
                                                                                                fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace,
                                                                                                modifier = Modifier.padding(horizontal = 8.dp, vertical = 5.dp)
                                                                                            )
                                                                                        }
                                                                                    }
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                }

                                                                AnimatedVisibility(
    visible = canUseTerminal && (debugSection == "ALL" || debugSection == "E2EE"),
    enter = atriExpandIn(reducedMotion),
    exit = atriExpandOut(reducedMotion)
) {
                                                                    AtriSurfaceCard(containerColor = palette.cardBg, contentPadding = PaddingValues(16.dp)) {
                                                                        Column(
                                                                            modifier = Modifier.fillMaxWidth(),
                                                                            verticalArrangement = Arrangement.spacedBy(12.dp)
                                                                        ) {
                                                                            Row(
                                                                                modifier = Modifier.fillMaxWidth(),
                                                                                horizontalArrangement = Arrangement.SpaceBetween,
                                                                                verticalAlignment = Alignment.CenterVertically
                                                                            ) {
                                                                                DiagnosticCardHeader(
                                                                                    icon = Icons.Rounded.Terminal,
                                                                                    title = "Терминал станции (E2EE)",
                                                                                    subtitle = termE2eeStatus,
                                                                                    accentColor = if (termE2eeReady) TypeUI.Success else palette.accent,
                                                                                    badge = if (termE2eeReady) "Готов" else "Подключить",
                                                                                    modifier = Modifier.weight(1f)
                                                                                )
                                                                                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                                                                                    if (termOutputLog.isNotBlank()) {
                                                                                        IconButton(
                                                                                            onClick = { termOutputLog = "" },
                                                                                            modifier = Modifier.size(48.dp).clip(CircleShape).background(palette.cardHighBg)
                                                                                        ) {
                                                                                            Icon(Icons.Rounded.DeleteOutline, contentDescription = "Очистить вывод", tint = TypeUI.Destructive, modifier = Modifier.size(18.dp))
                                                                                        }
                                                                                    }
                                                                                    AtriPillButton(
                                                                                        text = if (termE2eeReady) "Обновить" else "Подключить",
                                                                                        accentColor = palette.accent,
                                                                                        onClick = { client.termE2eeInit() }
                                                                                    )
                                                                                }
                                                                            }
                                                                            LazyRow(
                                                                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                                                                modifier = Modifier.fillMaxWidth()
                                                                            ) {
                                                                                val quickCommands = listOf("uptime", "free -m", "uname -a", "ps | head -n 12")
                                                                                items(quickCommands.size) { index ->
                                                                                    val qc = quickCommands[index]
                                                                                    Surface(
                                                                                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                                                                                        color = palette.cardHighBg,
                                                                                        border = BorderStroke(1.dp, TypeUI.Hairline),
                                                                                        modifier = Modifier.clickable {
                                                                                            termOutputLog = (termOutputLog + "\n$ $qc").trim()
                                                                                            client.termE2eeExec(qc)
                                                                                        }
                                                                                    ) {
                                                                                        Text(qc.substringBefore(" "), color = TypeUI.TextPrimary, fontSize = 11.sp, modifier = Modifier.padding(horizontal = 12.dp, vertical = 7.dp))
                                                                                    }
                                                                                }
                                                                            }
                                                                            Row(
                                                                                verticalAlignment = Alignment.CenterVertically,
                                                                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                                                                modifier = Modifier.fillMaxWidth()
                                                                            ) {
                                                                                OutlinedTextField(
                                                                                    value = termCmdInput,
                                                                                    onValueChange = { termCmdInput = it },
                                                                                    placeholder = { Text("sh команда (шифруется E2EE)...", fontSize = 12.sp) },
                                                                                    singleLine = true,
                                                                                    modifier = Modifier.weight(1f).heightIn(min = 52.dp),
                                                                                    shape = RoundedCornerShape(12.dp)
                                                                                )
                                                                                IconButton(
                                                                                    onClick = {
                                                                                        val cmd = termCmdInput.trim()
                                                                                        if (cmd.isNotEmpty()) {
                                                                                            termOutputLog = (termOutputLog + "\n$ $cmd").trim()
                                                                                            client.termE2eeExec(cmd)
                                                                                            termCmdInput = ""
                                                                                        }
                                                                                    },
                                                                                    modifier = Modifier.size(48.dp).clip(CircleShape).background(palette.accent)
                                                                                ) {
                                                                                    Icon(Icons.Rounded.PlayArrow, contentDescription = "Выполнить", tint = palette.onAccent)
                                                                                }
                                                                            }
                                                                            if (termOutputLog.isNotBlank()) {
                                                                                Column(
                                                                                    modifier = Modifier
                                                                                        .fillMaxWidth()
                                                                                        .heightIn(max = 220.dp)
                                                                                        .clip(RoundedCornerShape(12.dp))
                                                                                        .background(Color(0xFF070A08))
                                                                                        .verticalScroll(rememberScrollState())
                                                                                        .padding(12.dp)
                                                                                ) {
                                                                                    Text(
                                                                                        termOutputLog,
                                                                                        color = Color(0xFF7CFF9E),
                                                                                        fontSize = 11.sp,
                                                                                        lineHeight = 15.sp,
                                                                                        fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace
                                                                                    )
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                }

                                                                AnimatedVisibility(
    visible = debugSection == "ALL" || debugSection == "HW",
    enter = atriExpandIn(reducedMotion),
    exit = atriExpandOut(reducedMotion)
) {
                                                                    AtriActionBannerCard(
                                                                        icon = Icons.Rounded.GraphicEq,
                                                                        title = "Тест динамиков",
                                                                        subtitle = "Проверка аудиовыхода колонки",
                                                                        accentColor = palette.accent,
                                                                        trailingIcon = Icons.Rounded.PlayArrow,
                                                                        onClick = { client.audioTest() }
                                                                    )
                                                                }
                                                            }
                                                        }
                                                    }
                                                    SpeakerSettingsPage.INTEGRATIONS,
                                                    SpeakerSettingsPage.ROOT -> Unit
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
                        }
                        AppTab.INTEGRATIONS -> {
                            RenderIntegrations(onBack = null)
                        }

                        AppTab.SETTINGS -> {
                            AnimatedContent(
                                targetState = appSettingsPage,
                                transitionSpec = {
                                    val forward = targetState != AppSettingsPage.ROOT
                                    val dir = if (forward) 1 else -1
                                    atriSharedAxisX(dir, reducedMotion, slideFraction = 0.14f)
},
                                label = "appSettingsTransition"
                            ) { curPage ->
                                LazyColumn(
                                    modifier = Modifier.fillMaxSize().statusBarsPadding().padding(horizontal = 16.dp),
                                    verticalArrangement = Arrangement.spacedBy(10.dp),
                                    contentPadding = PaddingValues(top = 12.dp, bottom = 100.dp)
                                ) {
                                    if (curPage == AppSettingsPage.ROOT) {
                                        item {
                                            AtriSheetHeader(title = "Настройки приложения")
                                        }
                                        item {
                                            AtriSectionTitle(
                                                text = "Интерфейс",
                                                modifier = Modifier.padding(top = 8.dp, bottom = 2.dp)
                                            )
                                        }
                                        item {
                                            AtriSettingsRow(
                                                icon = Icons.Rounded.Palette,
                                                title = "Оформление и палитра",
                                                subtitle = "${surfaceMode.label} • ${palette.label}",
                                                accentColor = palette.accent,
                                                onClick = { appSettingsPage = AppSettingsPage.PALETTE }
                                            )
                                        }
                                        item {
                                            AtriSectionTitle(
                                                text = "Приложение",
                                                modifier = Modifier.padding(top = 8.dp, bottom = 2.dp)
                                            )
                                        }
                                        item {
                                            Column(modifier = Modifier.fillMaxWidth()) {
                                                AtriSettingsRow(
                                                    icon = Icons.Rounded.InstallMobile,
                                                    title = "Обновление приложения",
                                                    subtitle = "Версия $curAppVer",
                                                    accentColor = palette.accent,
                                                    onClick = { appSettingsPage = AppSettingsPage.APP_UPDATES }
                                                )
                                                HorizontalDivider(color = TypeUI.Hairline, modifier = Modifier.padding(start = 68.dp))
                                                AtriSettingsRow(
                                                    icon = Icons.Rounded.Info,
                                                    title = "О приложении",
                                                    subtitle = "AtriOS Control • $curAppVer",
                                                    accentColor = palette.accent,
                                                    onClick = { appSettingsPage = AppSettingsPage.APP_ABOUT }
                                                )
                                            }
                                        }
                                    } else {
                                        item {
                                            Column(
                                                modifier = Modifier.fillMaxWidth().padding(bottom = 4.dp),
                                                verticalArrangement = Arrangement.spacedBy(6.dp)
                                            ) {
                                                AtriSheetHeader(
                                                    title = curPage.title,
                                                    onBack = { appSettingsPage = AppSettingsPage.ROOT }
                                                )
                                                if (curPage.subtitle.isNotBlank()) {
                                                    Text(
                                                        text = curPage.subtitle,
                                                        color = TypeUI.TextSecondary,
                                                        fontSize = 14.sp,
                                                        lineHeight = 19.sp
                                                    )
                                                }
                                            }
                                        }
                                        when (curPage) {
                                            AppSettingsPage.PALETTE -> {
                                                item {
                                                    AtriSurfaceCard(containerColor = palette.cardBg) {
                                                        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                                                            AtriSectionTitle(text = "Режим оформления")
                                                            Row(
                                                                modifier = Modifier.fillMaxWidth(),
                                                                horizontalArrangement = Arrangement.spacedBy(8.dp)
                                                            ) {
                                                                SurfaceMode.entries.forEach { mode ->
                                                                    val sel = surfaceMode == mode
                                                                    Surface(
                                                                        onClick = { onSurfaceModeChange(mode) },
                                                                        modifier = Modifier.weight(1f).height(44.dp),
                                                                        shape = RoundedCornerShape(14.dp),
                                                                        color = if (sel) palette.accent.copy(alpha = 0.18f) else palette.cardHighBg,
                                                                        border = BorderStroke(
                                                                            width = if (sel) 1.5.dp else 1.dp,
                                                                            color = if (sel) palette.accent else TypeUI.Hairline
                                                                        )
                                                                    ) {
                                                                        Box(contentAlignment = Alignment.Center) {
                                                                            Text(
                                                                                text = mode.label,
                                                                                color = if (sel) palette.accent else TypeUI.TextPrimary,
                                                                                fontSize = 13.sp,
                                                                                fontWeight = if (sel) FontWeight.Bold else FontWeight.Medium,
                                                                                maxLines = 1
                                                                            )
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                                item {
                                                    AtriSurfaceCard(containerColor = palette.cardBg) {
                                                        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                                                            AtriSectionTitle(text = "Выберите палитру приложения")
                                                            AppPalette.entries.forEach { p ->
                                                                val sel = p.id == palette.id
                                                                Row(
                                                                    modifier = Modifier
                                                                        .fillMaxWidth()
                                                                        .clip(RoundedCornerShape(16.dp))
                                                                        .background(if (sel) p.accent.copy(alpha = 0.14f) else palette.cardHighBg)
                                                                        .border(1.dp, if (sel) p.accent else TypeUI.Hairline, RoundedCornerShape(16.dp))
                                                                        .clickable { onPaletteChange(p) }
                                                                        .padding(horizontal = 14.dp, vertical = 12.dp),
                                                                    verticalAlignment = Alignment.CenterVertically,
                                                                    horizontalArrangement = Arrangement.spacedBy(12.dp)
                                                                ) {
                                                                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                                                        Box(Modifier.size(20.dp).clip(CircleShape).background(p.aura1))
                                                                        Box(Modifier.size(20.dp).clip(CircleShape).background(p.aura2))
                                                                        Box(Modifier.size(20.dp).clip(CircleShape).background(p.aura3))
                                                                    }
                                                                    Text(p.label, color = TypeUI.TextPrimary, fontWeight = if (sel) FontWeight.Bold else FontWeight.Medium, modifier = Modifier.weight(1f))
                                                                    if (sel) Icon(Icons.Rounded.CheckCircle, contentDescription = null, tint = p.accent)
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                                item {
                                                    val savedCustom = remember { storage.loadCustomColors() }
                                                    var customAccent by remember {
                                                        mutableStateOf(if (palette.id == "custom") palette.accent else Color(savedCustom.first))
                                                    }
                                                    var customSecondary by remember {
                                                        mutableStateOf(if (palette.id == "custom") palette.aura2 else Color(savedCustom.second))
                                                    }
                                                    var accentHue by remember {
                                                        mutableFloatStateOf(
                                                            FloatArray(3).also {
                                                                android.graphics.Color.colorToHSV(customAccent.toArgb(), it)
                                                            }[0]
                                                        )
                                                    }
                                                    var secondaryHue by remember {
                                                        mutableFloatStateOf(
                                                            FloatArray(3).also {
                                                                android.graphics.Color.colorToHSV(customSecondary.toArgb(), it)
                                                            }[0]
                                                        )
                                                    }
                                                    val swatches = listOf(
                                                        Color(0xFF00E5FF), Color(0xFFFF2E7A), Color(0xFFFFEE00),
                                                        Color(0xFF00E676), Color(0xFFB388FF), Color(0xFFFF6D00),
                                                        Color(0xFF448AFF), Color(0xFFFF5252)
                                                    )
                                                    val isCustomActive = palette.id == "custom"
                                                    AtriSurfaceCard(
                                                        containerColor = palette.cardBg,
                                                        modifier = if (isCustomActive) {
                                                            Modifier.border(1.dp, palette.accent, RoundedCornerShape(TypeUI.RadiusCard))
                                                        } else Modifier
                                                    ) {
                                                        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                                                            Row(
                                                                modifier = Modifier.fillMaxWidth(),
                                                                horizontalArrangement = Arrangement.SpaceBetween,
                                                                verticalAlignment = Alignment.CenterVertically
                                                            ) {
                                                                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                                                    AtriIconBadge(
                                                                        icon = Icons.Rounded.ColorLens,
                                                                        tint = customAccent,
                                                                        size = 36.dp,
                                                                        iconSize = 18.dp
                                                                    )
                                                                    Text("Своя тема", color = TypeUI.TextPrimary, fontWeight = FontWeight.Bold, fontSize = 16.sp)
                                                                }
                                                                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                                                    Box(Modifier.size(20.dp).clip(CircleShape).background(customAccent))
                                                                    Box(Modifier.size(20.dp).clip(CircleShape).background(customSecondary))
                                                                }
                                                            }
                                                            Text("Акцентный цвет", color = TypeUI.TextSecondary, fontSize = 13.sp)
                                                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                                                swatches.forEach { sw ->
                                                                    Box(
                                                                        modifier = Modifier
                                                                            .size(28.dp)
                                                                            .clip(CircleShape)
                                                                            .background(sw)
                                                                            .border(
                                                                                if (sw.toArgb() == customAccent.toArgb()) 2.dp else 0.dp,
                                                                                Color.White,
                                                                                CircleShape
                                                                            )
                                                                            .clickable {
                                                                                customAccent = sw
                                                                                accentHue = FloatArray(3).also {
                                                                                    android.graphics.Color.colorToHSV(sw.toArgb(), it)
                                                                                }[0]
                                                                                onPaletteChange(AppPalette.custom(sw.toArgb(), customSecondary.toArgb()))
                                                                            }
                                                                    )
                                                                }
                                                            }
                                                            Slider(
                                                                value = accentHue,
                                                                onValueChange = { h ->
                                                                    accentHue = h
                                                                    val argb = android.graphics.Color.HSVToColor(floatArrayOf(h, 0.92f, 1.0f))
                                                                    customAccent = Color(argb)
                                                                    onPaletteChange(AppPalette.custom(argb, customSecondary.toArgb()))
                                                                },
                                                                valueRange = 0f..360f,
                                                                colors = SliderDefaults.colors(thumbColor = customAccent, activeTrackColor = customAccent)
                                                            )
                                                            Text("Цвет свечения сферы", color = TypeUI.TextSecondary, fontSize = 13.sp)
                                                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                                                swatches.forEach { sw ->
                                                                    Box(
                                                                        modifier = Modifier
                                                                            .size(28.dp)
                                                                            .clip(CircleShape)
                                                                            .background(sw)
                                                                            .border(
                                                                                if (sw.toArgb() == customSecondary.toArgb()) 2.dp else 0.dp,
                                                                                Color.White,
                                                                                CircleShape
                                                                            )
                                                                            .clickable {
                                                                                customSecondary = sw
                                                                                secondaryHue = FloatArray(3).also {
                                                                                    android.graphics.Color.colorToHSV(sw.toArgb(), it)
                                                                                }[0]
                                                                                onPaletteChange(AppPalette.custom(customAccent.toArgb(), sw.toArgb()))
                                                                            }
                                                                    )
                                                                }
                                                            }
                                                            Slider(
                                                                value = secondaryHue,
                                                                onValueChange = { h ->
                                                                    secondaryHue = h
                                                                    val argb = android.graphics.Color.HSVToColor(floatArrayOf(h, 0.92f, 1.0f))
                                                                    customSecondary = Color(argb)
                                                                    onPaletteChange(AppPalette.custom(customAccent.toArgb(), argb))
                                                                },
                                                                valueRange = 0f..360f,
                                                                colors = SliderDefaults.colors(thumbColor = customSecondary, activeTrackColor = customSecondary)
                                                            )
                                                        }
                                                    }
                                                }
                                            }
                                            AppSettingsPage.APP_UPDATES -> {
                                                item {
                                                    AppUpdateCard(
                                                        palette = palette,
                                                        curAppVer = curAppVer,
                                                        appUpdateStatusMsg = appUpdateStatusMsg,
                                                        availableAppUpdate = availableAppUpdate,
                                                        appUpdateProgress = appUpdateProgress,
                                                        checkingAppUpdate = checkingAppUpdate,
                                                        onCheckAppUpdate = {
                                                            scope.launch {
                                                                checkingAppUpdate = true
                                                                appUpdateStatusMsg = "Проверка обновлений..."
                                                                val found = AppUpdater.checkForUpdate(context)
                                                                availableAppUpdate = found
                                                                checkingAppUpdate = false
                                                                appUpdateStatusMsg = if (found != null) {
                                                                    "Доступна новая версия v${found.version}"
                                                                } else {
                                                                    "Установлена актуальная версия v$curAppVer"
                                                                }
                                                            }
                                                        },
                                                        onDownloadAndInstallApp = { rel ->
                                                            scope.launch {
                                                                appUpdateProgress = 0f
                                                                val res = AppUpdater.downloadAndInstall(context, rel) { p -> appUpdateProgress = p }
                                                                appUpdateProgress = null
                                                                res.onFailure { e -> snackbarHostState.showSnackbar("Ошибка загрузки APK: ${e.message}") }
                                                            }
                                                        }
                                                    )
                                                }
                                            }
                                            AppSettingsPage.APP_ABOUT -> {
                                                item {
                                                    Column(
                                                        modifier = Modifier.fillMaxWidth(),
                                                        verticalArrangement = Arrangement.spacedBy(12.dp)
                                                    ) {
                                                        AtriSurfaceCard(
                                                            containerColor = palette.cardBg,
                                                            contentPadding = PaddingValues(20.dp)
                                                        ) {
                                                            Row(
                                                                modifier = Modifier.fillMaxWidth(),
                                                                verticalAlignment = Alignment.CenterVertically,
                                                                horizontalArrangement = Arrangement.spacedBy(14.dp)
                                                            ) {
                                                                AtriIconBadge(
                                                                    icon = Icons.Rounded.GraphicEq,
                                                                    tint = palette.accent,
                                                                    size = 52.dp,
                                                                    iconSize = 26.dp
                                                                )
                                                                Column(
                                                                    modifier = Modifier.weight(1f),
                                                                    verticalArrangement = Arrangement.spacedBy(4.dp)
                                                                ) {
                                                                    Row(
                                                                        verticalAlignment = Alignment.CenterVertically,
                                                                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                                                                    ) {
                                                                        Text(
                                                                            text = "AtriOS Control",
                                                                            color = TypeUI.TextPrimary,
                                                                            fontSize = 18.sp,
                                                                            fontWeight = FontWeight.Bold
                                                                        )
                                                                        Surface(
                                                                            shape = RoundedCornerShape(TypeUI.RadiusPill),
                                                                            color = palette.accent.copy(alpha = 0.16f)
                                                                        ) {
                                                                            Text(
                                                                                text = "v$curAppVer",
                                                                                color = palette.accent,
                                                                                fontSize = 11.sp,
                                                                                fontWeight = FontWeight.SemiBold,
                                                                                modifier = Modifier.padding(horizontal = 8.dp, vertical = 2.dp)
                                                                            )
                                                                        }
                                                                    }
                                                                    Text(
                                                                        text = "Управление колонками AtriOS",
                                                                        color = TypeUI.TextSecondary,
                                                                        fontSize = 13.sp
                                                                    )
                                                                }
                                                            }
                                                        }

                                                        AtriSurfaceCard(
                                                            containerColor = palette.cardBg,
                                                            contentPadding = PaddingValues(vertical = 6.dp)
                                                        ) {
                                                            Column(Modifier.fillMaxWidth()) {
                                                                AtriSettingsRow(
                                                                    icon = Icons.Rounded.SystemUpdate,
                                                                    title = "Обновление приложения",
                                                                    subtitle = "Установлена v$curAppVer",
                                                                    accentColor = palette.accent,
                                                                    onClick = { appSettingsPage = AppSettingsPage.APP_UPDATES }
                                                                )
                                                                HorizontalDivider(
                                                                    color = TypeUI.Hairline,
                                                                    modifier = Modifier.padding(start = 68.dp)
                                                                )
                                                                AtriSettingsRow(
                                                                    icon = Icons.Rounded.Code,
                                                                    title = "GitHub проекта",
                                                                    subtitle = "github.com/leftymods/AtriOS",
                                                                    accentColor = palette.accent,
                                                                    onClick = {
                                                                        runCatching {
                                                                            context.startActivity(
                                                                                android.content.Intent(
                                                                                    android.content.Intent.ACTION_VIEW,
                                                                                    android.net.Uri.parse("https://github.com/leftymods/AtriOS")
                                                                                )
                                                                            )
                                                                        }
                                                                    }
                                                                )
                                                            }
                                                        }

                                                        Text(
                                                            text = "AtriOS · leftymods",
                                                            color = TypeUI.TextSecondary.copy(alpha = 0.65f),
                                                            fontSize = 12.sp,
                                                            modifier = Modifier.align(Alignment.CenterHorizontally).padding(top = 4.dp)
                                                        )
                                                    }
                                                }
                                            }
                                            AppSettingsPage.ROOT -> Unit
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

        // Volume quick-sheet overlay accessible right from the main Wave screen!
        if (showVolumeSheet) {
            ModalBottomSheet(
                onDismissRequest = { showVolumeSheet = false },
                containerColor = palette.surfaceBg
            ) {
                Box(modifier = Modifier.padding(horizontal = 16.dp, vertical = 10.dp).padding(bottom = 24.dp)) {
                    AudioCard(
                        volume = sliderVol,
                        mute = status.mute,
                        speakersDesc = status.speakersDesc,
                        onVolumeChange = { dispatchVolumeLive(it, forceCommit = false) },
                        onVolumeCommit = { dispatchVolumeLive(latestSliderPctRef.get().toFloat(), forceCommit = true) },
                        onToggleMute = { client.setMute(!status.mute) },
                        onAudioTest = { client.audioTest() },
                        showAudioTest = false
                    )
                }
            }
        }

        // 5-Band Live Equalizer Bottom Sheet!
        if (showEqSheet) {
            val eqSheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
            ModalBottomSheet(
                onDismissRequest = { showEqSheet = false },
                sheetState = eqSheetState,
                containerColor = palette.surfaceBg
            ) {
                EqualizerPanel(
                    eq = status.eq,
                    palette = palette,
                    onApplyEq = { en, pr, b ->
                        pendingEqUntilRef.set(System.currentTimeMillis() + 2500L)
                        status = status.copy(eq = status.eq.copy(enabled = en, preset = pr, bands = b))
                        client.setEq(en, pr, b)
                    },
                    onApplyTrims = { woo, twe, hp, qEn, qFloor, qBlend ->
                        val qFlag = if (qEn) "1" else "0"
                        client.termE2eeExec("/usr/lib/atrios/rotaryd trims set $woo $twe $hp $qFlag $qFloor $qBlend")
                    }
                )
            }
        }

        if (showAddSpeakerSheet) {
            AddSpeakerSheet(
                palette = palette,
                adapter = adapter,
                hasBtPermissions = hasPerms,
                savedSpeakers = uniqueSavedSpeakers,
                isConnecting = isConnecting,
                connStatusText = connText,
                onRequestBtPermissions = {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                        permLauncher.launch(
                            arrayOf(
                                Manifest.permission.BLUETOOTH_CONNECT,
                                Manifest.permission.BLUETOOTH_SCAN
                            )
                        )
                    } else {
                        permLauncher.launch(arrayOf(Manifest.permission.ACCESS_FINE_LOCATION))
                    }
                },
                onConnectDiscovered = { mac, _ ->
                    val dev = runCatching { adapter?.getRemoteDevice(mac) }.getOrNull()
                    if (dev != null) {
                        connectingMac = dev.address
                        autoConnectState = "trying"
                        speakerTab = SpeakerTab.CONTROL
                        speakerSettingsPage = SpeakerSettingsPage.ROOT
                        selectedTab = AppTab.HOME
                        client.connect(dev)
                    } else {
                        scope.launch {
                            snackbarHostState.showSnackbar("Не удалось подключиться к $mac по Bluetooth")
                        }
                    }
                },
                onForgetSpeaker = { mac ->
                    savedSpeakers = storage.removeSpeaker(mac)
                    if (openedSpeakerMac.equals(mac, ignoreCase = true)) {
                        openedSpeakerMac = null
                        speakerTab = SpeakerTab.CONTROL
                        speakerSettingsPage = SpeakerSettingsPage.ROOT
                    }
                },
                onDismiss = { showAddSpeakerSheet = false }
            )
        }

        if (showRebootDialog) {
            AlertDialog(
                onDismissRequest = { showRebootDialog = false },
                containerColor = palette.cardBg,
                titleContentColor = TypeUI.TextPrimary,
                textContentColor = TypeUI.TextSecondary,
                shape = RoundedCornerShape(TypeUI.RadiusCard),
                title = { Text("Перезагрузить колонку?", fontWeight = FontWeight.SemiBold) },
                text = { Text("Соединение будет временно прервано на время перезагрузки.") },
                confirmButton = {
                    Button(
                        onClick = { showRebootDialog = false; client.reboot() },
                        shape = RoundedCornerShape(TypeUI.RadiusPill),
                        colors = ButtonDefaults.buttonColors(containerColor = palette.accent, contentColor = palette.onAccent)
                    ) { Text("Перезагрузить", fontWeight = FontWeight.SemiBold) }
                },
                dismissButton = {
                    TextButton(onClick = { showRebootDialog = false }) { Text("Отмена", color = TypeUI.TextSecondary) }
                }
            )
        }
    }
}

@Composable
private fun AtriIdOfflineLoginCard(
    palette: AppPalette,
    busy: Boolean,
    error: String?,
    onLogin: (String, String) -> Unit
) {
    var username by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    val passFocus = remember { FocusRequester() }
    val googlePicker = rememberLauncherForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { res ->
        if (res.resultCode == Activity.RESULT_OK) {
            val email = res.data?.getStringExtra(AccountManager.KEY_ACCOUNT_NAME)?.trim().orEmpty()
            if (email.isNotBlank()) {
                username = email
                runCatching { passFocus.requestFocus() }
            }
        }
    }

    AtriSurfaceCard(containerColor = palette.cardBg) {
        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                AtriIconBadge(
                    icon = Icons.Rounded.VerifiedUser,
                    tint = palette.accent,
                    size = 36.dp,
                    iconSize = 18.dp
                )
                Text("Войти по AtriOS ID", fontWeight = FontWeight.Bold, color = TypeUI.TextPrimary, fontSize = 16.sp)
            }
            Text(
                "Восстановите колонку из защищённого облака без повторной настройки по Bluetooth.",
                color = TypeUI.TextSecondary,
                fontSize = 13.sp,
                lineHeight = 18.sp
            )
            OutlinedButton(
                onClick = {
                    val intent = AccountManager.newChooseAccountIntent(
                        null, null, arrayOf("com.google"), null, null, null, null
                    )
                    googlePicker.launch(intent)
                },
                enabled = !busy,
                modifier = Modifier.fillMaxWidth(),
                shape = RoundedCornerShape(14.dp)
            ) {
                Icon(Icons.Rounded.Email, contentDescription = null, tint = palette.accent, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(8.dp))
                Text("Выбрать почту Google", color = TypeUI.TextPrimary)
            }
            OutlinedTextField(
                value = username,
                onValueChange = { username = it },
                label = { Text("Почта Google или логин") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
                shape = RoundedCornerShape(14.dp)
            )
            OutlinedTextField(
                value = password,
                onValueChange = { password = it },
                label = { Text("Мастер-пароль") },
                visualTransformation = PasswordVisualTransformation(),
                singleLine = true,
                modifier = Modifier.fillMaxWidth().focusRequester(passFocus),
                shape = RoundedCornerShape(14.dp)
            )
            if (!error.isNullOrBlank()) {
                Text(error, color = TypeUI.Destructive, fontSize = 12.sp)
            }
            Button(
                onClick = { onLogin(username, password) },
                enabled = !busy && username.trim().length >= 3 && password.length >= 6,
                modifier = Modifier.fillMaxWidth().height(48.dp),
                shape = RoundedCornerShape(TypeUI.RadiusPill),
                colors = ButtonDefaults.buttonColors(containerColor = palette.accent, contentColor = palette.onAccent)
            ) {
                if (busy) {
                    CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp, color = palette.onAccent)
                } else {
                    Text("Войти и подключиться", fontWeight = FontWeight.Bold)
                }
            }
        }
    }
}

@Composable
private fun DiagnosticCardHeader(
    title: String,
    subtitle: String? = null,
    icon: ImageVector,
    accentColor: Color,
    badge: String? = null,
    modifier: Modifier = Modifier
) {
    Row(
        modifier = modifier,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        AtriIconBadge(
            icon = icon,
            tint = accentColor,
            containerColor = accentColor.copy(alpha = 0.14f),
            size = 42.dp,
            iconSize = 21.dp
        )
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(2.dp)
        ) {
            Text(
                text = title,
                color = TypeUI.TextPrimary,
                fontWeight = FontWeight.SemiBold,
                fontSize = 16.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            if (!subtitle.isNullOrBlank()) {
                Text(
                    text = subtitle,
                    color = TypeUI.TextSecondary,
                    fontSize = 12.sp,
                    lineHeight = 16.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
        if (badge != null) {
            Surface(
                shape = RoundedCornerShape(TypeUI.RadiusPill),
                color = accentColor.copy(alpha = 0.13f)
            ) {
                Text(
                    text = badge,
                    color = accentColor,
                    fontSize = 11.sp,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.padding(horizontal = 9.dp, vertical = 4.dp)
                )
            }
        }
    }
}

@Composable
private fun DeviceFactTile(
    label: String,
    value: String,
    icon: ImageVector,
    accentColor: Color,
    modifier: Modifier = Modifier
) {
    Surface(
        modifier = modifier,
        shape = RoundedCornerShape(16.dp),
        color = accentColor.copy(alpha = 0.07f),
        border = BorderStroke(1.dp, accentColor.copy(alpha = 0.16f))
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(7.dp)
        ) {
            AtriIconBadge(
                icon = icon,
                tint = accentColor,
                containerColor = accentColor.copy(alpha = 0.13f),
                size = 34.dp,
                iconSize = 17.dp
            )
            Text(
                text = label,
                color = TypeUI.TextSecondary,
                fontSize = 11.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            Text(
                text = value,
                color = TypeUI.TextPrimary,
                fontWeight = FontWeight.SemiBold,
                fontSize = 14.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        }
    }
}

@Composable
private fun DeviceInfoRow(label: String, value: String) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 4.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(
            text = label,
            color = TypeUI.TextSecondary,
            fontSize = 14.sp,
            modifier = Modifier.weight(0.45f),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
        Spacer(Modifier.width(12.dp))
        Text(
            text = value,
            color = TypeUI.TextPrimary,
            fontWeight = FontWeight.Medium,
            fontSize = 14.sp,
            textAlign = TextAlign.End,
            modifier = Modifier.weight(0.55f),
            maxLines = 2,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
private fun InfoRow(label: String, value: String) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(label, color = TypeUI.TextSecondary, fontSize = 14.sp)
        Text(value, color = TypeUI.TextPrimary, fontWeight = FontWeight.Medium, fontSize = 14.sp)
    }
}

@Composable
private fun OfflineGuardBox(
    isOnline: Boolean,
    onOfflineTap: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit
) {
    Box(modifier = modifier.fillMaxWidth()) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .alpha(if (isOnline) 1f else 0.42f)
        ) {
            content()
        }
        if (!isOnline) {
            Box(
                modifier = Modifier
                    .matchParentSize()
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                        onClick = onOfflineTap
                    )
            )
        }
    }
}
