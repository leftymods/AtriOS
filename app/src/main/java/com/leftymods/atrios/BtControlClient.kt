package com.leftymods.atrios

import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.BluetoothDevice
import android.bluetooth.BluetoothSocket
import android.os.Handler
import android.os.Looper
import com.leftymods.atrios.model.AiStatus
import com.leftymods.atrios.model.AlarmItem
import com.leftymods.atrios.model.DeviceCapabilities
import com.leftymods.atrios.model.EqStatus
import com.leftymods.atrios.model.MusicQuality
import com.leftymods.atrios.model.OtaStatus
import com.leftymods.atrios.model.AtriPluginInfo
import com.leftymods.atrios.model.SpeakerStatus
import com.leftymods.atrios.model.TimerItem
import com.leftymods.atrios.model.VqeStatus
import com.leftymods.atrios.model.VoicePreference
import com.leftymods.atrios.model.WeatherOption
import com.leftymods.atrios.model.WeatherSettings
import com.leftymods.atrios.model.YMusicStatus
import com.leftymods.atrios.model.YMusicAlbum
import com.leftymods.atrios.model.YMusicCollection
import com.leftymods.atrios.model.YMusicOrb
import com.leftymods.atrios.model.YMusicTrack
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.net.URL
import javax.net.ssl.HttpsURLConnection
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.IOException
import java.io.InputStreamReader
import java.io.OutputStreamWriter
import java.net.ConnectException
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.UUID
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import javax.net.ssl.SSLHandshakeException

data class DebugLogEntry(
    val time: String,
    val level: String, // "OK", "INFO", "WARN", "ERR"
    val tag: String,   // "RELAY", "OFFLOAD", "BT", "SYS"
    val message: String
)

object DebugLogStore {
    private const val MAX_ENTRIES = 150
    private val mainHandler = Handler(Looper.getMainLooper())
    private val timeFmt = SimpleDateFormat("HH:mm:ss.SSS", Locale.US)
    val entries = CopyOnWriteArrayList<DebugLogEntry>()
    val totalRequests = AtomicInteger(0)
    val errorCount = AtomicInteger(0)
    val retryCount = AtomicInteger(0)
    @Volatile var lastLatencyMs: Long = 0L
    @Volatile var avgLatencyMs: Long = 0L
    private var latencySamples: Long = 0L
    @Volatile var version: Int = 0
    @Volatile var onChanged: (() -> Unit)? = null

    fun recordLatency(ms: Long) {
        if (ms < 0L) return
        lastLatencyMs = ms
        latencySamples++
        avgLatencyMs = if (latencySamples == 1L) ms else ((avgLatencyMs * 4L + ms) / 5L)
        version++
        notifyChangedOnMain()
    }

    private fun notifyChangedOnMain() {
        val cb = onChanged ?: return
        if (Looper.myLooper() == Looper.getMainLooper()) {
            cb.invoke()
        } else {
            mainHandler.post { onChanged?.invoke() }
        }
    }

    fun log(level: String, tag: String, msg: String) {
        val ts = synchronized(timeFmt) { timeFmt.format(Date()) }
        entries.add(0, DebugLogEntry(ts, level, tag, msg))
        while (entries.size > MAX_ENTRIES) {
            entries.removeAt(entries.size - 1)
        }
        if (level == "ERR") errorCount.incrementAndGet()
        if (level == "WARN") retryCount.incrementAndGet()
        version++
        notifyChangedOnMain()
    }

    fun clear() {
        entries.clear()
        totalRequests.set(0)
        errorCount.set(0)
        retryCount.set(0)
        lastLatencyMs = 0L
        avgLatencyMs = 0L
        latencySamples = 0L
        version++
        notifyChangedOnMain()
    }

    fun dumpText(): String = entries.joinToString("\n") { "[${it.time}] [${it.level}] [${it.tag}] ${it.message}" }
}

class BtControlClient(
    private val scope: CoroutineScope,
    private val onStatus: (SpeakerStatus) -> Unit,
    private val onVolumePush: (Int, Boolean) -> Unit,
    private val onButtonsPush: (Boolean, Boolean) -> Unit = { _, _ -> },
    private val onOtaUpdate: (OtaStatus) -> Unit = {},
    private val onYMusicUpdate: (YMusicStatus) -> Unit = {},
    private val onYMusicSeekRejected: (String) -> Unit = {},
    private val onYMusicSearchResults: (List<YMusicTrack>, List<YMusicAlbum>) -> Unit = { _, _ -> },
    private val onYMusicOrbsUpdate: (List<YMusicOrb>) -> Unit = {},
    private val onYMusicCollectionUpdate: (YMusicCollection) -> Unit = {},
    private val onWeatherForecast: (String) -> Unit = {},
    private val onTimersUpdate: (List<TimerItem>) -> Unit = {},
    private val onAlarmsUpdate: (List<AlarmItem>) -> Unit = {},
    private val onAlertSoundsUpdate: (String, String, List<Pair<String, String>>) -> Unit = { _, _, _ -> },
    private val onAtriPluginsUpdate: (Boolean, List<AtriPluginInfo>) -> Unit = { _, _ -> },
    private val onBtSpeakerPush: (Boolean) -> Unit = {},
    private val onRelayInfo: (String, String, String) -> Unit = { _, _, _ -> },
    private val onTermE2eeState: (Boolean, String) -> Unit = { _, _ -> },
    private val onTermE2eeOutput: (String) -> Unit = {},
    private val onLoadPinnedStationKey: (String) -> String = { "" },
    private val onPinStationKey: (String, String) -> Unit = { _, _ -> },
    private val onMessage: (String, Boolean) -> Unit = { _, _ -> },
    private val onConnectionState: (Boolean, String, BluetoothDevice?) -> Unit
) {
    companion object {
        val SPP_UUID: UUID = UUID.fromString("00001101-0000-1000-8000-00805F9B34FB")
        private val DEVICE_ID_RE = Regex("^[a-zA-Z0-9_-]{3,48}$")
    }

    private var socket: BluetoothSocket? = null
    private var writer: OutputStreamWriter? = null
    private var readJob: Job? = null
    private val writeMutex = Mutex()
    private val coalescedJobs = java.util.concurrent.ConcurrentHashMap<String, Job>()
    private var activeDevice: BluetoothDevice? = null
    private var relayJob: Job? = null
    @Volatile private var relayGateway: String = ""
    @Volatile private var relayDeviceId: String = ""
    @Volatile private var relayToken: String = ""
    @Volatile private var relayActive: Boolean = false
    @Volatile private var relaySpeakerOnline: Boolean = false
    @Volatile private var lastErrorToastMs: Long = 0L
    @Volatile private var userDisconnected: Boolean = false
    private val sessionGen = java.util.concurrent.atomic.AtomicLong(0L)
    @Volatile private var directYmToken: String = ""
    @Volatile private var directYmUid: Long = 0L
    @Volatile private var searchJob: Job? = null
    @Volatile private var termSid: String = ""
    @Volatile private var termSharedKey: ByteArray? = null
    @Volatile private var termPhonePubHex: String = ""
    @Volatile private var termClientNonceHex: String = ""
    @Volatile private var termPhonePriv: ByteArray? = null
    @Volatile private var termInitInFlight: Boolean = false
    @Volatile private var pendingTermCommand: String? = null

    fun isRelayActive(): Boolean = relayActive && writer == null

    fun termE2eeInit(queuedCommand: String? = null) {
        if (!queuedCommand.isNullOrBlank()) {
            pendingTermCommand = queuedCommand
        }
        if (termInitInFlight) return
        termInitInFlight = true
        val priv = E2eeCrypto.randomBytes(32)
        val pub = E2eeCrypto.x25519PublicKey(priv)
        val nonce = E2eeCrypto.randomBytes(16)
        termPhonePriv = priv
        termPhonePubHex = E2eeCrypto.hexEncode(pub)
        termClientNonceHex = E2eeCrypto.hexEncode(nonce)
        termSid = ""
        termSharedKey = null
        sendCommand(
            JSONObject()
                .put("cmd", "term_e2ee_init")
                .put("client_pub", termPhonePubHex)
                .put("client_nonce", termClientNonceHex)
        )
    }

    fun termE2eeExec(command: String) {
        val sid = termSid
        val shared = termSharedKey
        val pubHex = termPhonePubHex
        if (sid.isBlank() || shared == null || pubHex.isBlank()) {
            termE2eeInit(queuedCommand = command)
            onTermE2eeState(false, "Подключение E2EE… команда выполнится автоматически")
            return
        }
        val iv = E2eeCrypto.randomBytes(12)
        val (ct, mac) = E2eeCrypto.encrypt(shared, iv, command.toByteArray(Charsets.UTF_8))
        DebugLogStore.log("INFO", "E2EE", "tx encrypted cmd (${ct.size}B ciphertext; relay cannot read)")
        sendCommand(
            JSONObject()
                .put("cmd", "term_e2ee_exec")
                .put("sid", sid)
                .put("pub", pubHex)
                .put("iv", E2eeCrypto.hexEncode(iv))
                .put("ct", E2eeCrypto.hexEncode(ct))
                .put("mac", E2eeCrypto.hexEncode(mac))
        )
    }

    fun setDirectYMusicAuth(token: String, uid: Long = 0L) {
        if (token.isNotBlank()) directYmToken = token.trim().removePrefix("OAuth ").trim()
        if (uid > 0L) directYmUid = uid
    }

    fun setSavedRelayConfig(gatewayUrl: String, deviceId: String, token: String) {
        if (gatewayUrl.startsWith("https://")) relayGateway = gatewayUrl.trim().trimEnd('/')
        if (deviceId.isNotBlank()) relayDeviceId = deviceId.trim()
        if (token.isNotBlank()) relayToken = token.trim()
    }

    val btLastAttemptFailed = java.util.concurrent.atomic.AtomicBoolean(false)

    private fun isCurrentSession(session: Long): Boolean =
        sessionGen.get() == session && !userDisconnected

    private suspend fun emitConnectionState(
        session: Long,
        connected: Boolean,
        label: String,
        device: BluetoothDevice?
    ) {
        if (sessionGen.get() != session) return
        withContext(Dispatchers.Main) {
            if (sessionGen.get() == session) {
                onConnectionState(connected, label, device)
            }
        }
    }

    private fun startNewSession(): Long {
        val next = sessionGen.incrementAndGet()
        userDisconnected = false
        relayActive = false
        relaySpeakerOnline = false
        relayJob?.cancel()
        relayJob = null
        readJob?.cancel()
        readJob = null
        searchJob?.cancel()
        searchJob = null
        coalescedJobs.values.forEach { it.cancel() }
        coalescedJobs.clear()
        termSid = ""
        termSharedKey = null
        termPhonePubHex = ""
        termPhonePriv = null
        termInitInFlight = false
        pendingTermCommand = null
        closeQuietly()
        return next
    }

    @SuppressLint("MissingPermission")
    private fun openRfcommSocket(device: BluetoothDevice): BluetoothSocket {
        // 1. Standard secure RFCOMM SDP lookup (SPP UUID)
        var s: BluetoothSocket? = null
        try {
            s = device.createRfcommSocketToServiceRecord(SPP_UUID)
            s.connect()
            DebugLogStore.log("OK", "BT", "Connected via secure RFCOMM SPP to ${device.name ?: device.address}")
            return s
        } catch (e: IOException) {
            DebugLogStore.log("WARN", "BT", "Secure RFCOMM SPP failed (${e.message}), trying insecure SPP")
            try { s?.close() } catch (_: Exception) {}
        }

        // 2. Insecure RFCOMM SDP lookup (SPP UUID)
        s = null
        try {
            s = device.createInsecureRfcommSocketToServiceRecord(SPP_UUID)
            s.connect()
            DebugLogStore.log("OK", "BT", "Connected via insecure RFCOMM SPP to ${device.name ?: device.address}")
            return s
        } catch (e: IOException) {
            DebugLogStore.log("WARN", "BT", "Insecure RFCOMM SPP failed (${e.message}), trying direct RFCOMM ch 1")
            try { s?.close() } catch (_: Exception) {}
        }

        // 3. Direct RFCOMM channel 1 via reflection (bypasses SDP when bluetoothd is absent on speaker)
        s = null
        try {
            val m = device.javaClass.getMethod("createRfcommSocket", Int::class.javaPrimitiveType)
            s = m.invoke(device, 1) as BluetoothSocket
            s.connect()
            DebugLogStore.log("OK", "BT", "Connected via direct RFCOMM ch 1 to ${device.name ?: device.address}")
            return s
        } catch (e: Exception) {
            try { s?.close() } catch (_: Exception) {}
            if (e is IOException) throw e
            val cause = e.cause
            if (cause is IOException) throw cause
            throw IOException("Direct RFCOMM ch 1 failed: ${e.message}", e)
        }
    }

    @SuppressLint("MissingPermission")
    fun connect(device: BluetoothDevice, failFast: Boolean = false) {
        // Already actively connected to this exact Bluetooth speaker: avoid redundant reconnect flicker.
        if (readJob?.isActive == true &&
            !userDisconnected &&
            !relayActive &&
            writer != null &&
            activeDevice?.address.equals(device.address, ignoreCase = true)
        ) {
            return
        }
        val mySession = startNewSession()
        btLastAttemptFailed.set(false)
        activeDevice = device
        readJob = scope.launch(Dispatchers.IO) {
            var eofStreak = 0
            while (isActive && isCurrentSession(mySession)) {
                var sock: BluetoothSocket? = null
                var out: OutputStreamWriter? = null
                val handshakeTimedOut = java.util.concurrent.atomic.AtomicBoolean(false)
                var wasConnected = false
                try {
                    emitConnectionState(mySession, false, "Ищем колонку…", device)
                    try {
                        @Suppress("DEPRECATION")
                        BluetoothAdapter.getDefaultAdapter()?.cancelDiscovery()
                    } catch (_: Exception) {}
                    val s = openRfcommSocket(device)
                    sock = s
                    if (!isCurrentSession(mySession)) {
                        closeSocket(s, null)
                        return@launch
                    }
                    val w = OutputStreamWriter(s.outputStream, Charsets.UTF_8)
                    out = w
                    socket = s
                    writer = w
                    emitConnectionState(mySession, false, "Проверяем соединение…", device)

                    // Strict AtriOS protocol handshake before accepting the BT device as a speaker.
                    // Prevents headphones, cars, or generic SPP devices from opening the speaker UI.
                    // Note: atrios-runtime also pushes an initial status frame on accept(); get_status
                    // guarantees a reply on older firmware too.
                    writeJson(JSONObject().put("cmd", "get_status"))
                    val reader = BufferedReader(InputStreamReader(s.inputStream, Charsets.UTF_8))
                    val handshakeDone = java.util.concurrent.atomic.AtomicBoolean(false)
                    val handshakeTimeoutJob = scope.launch(Dispatchers.IO) {
                        delay(5000)
                        if (!handshakeDone.get() && isCurrentSession(mySession)) {
                            handshakeTimedOut.set(true)
                            DebugLogStore.log("WARN", "BT", "Handshake timeout (5.0s) for ${device.name ?: device.address}; not an AtriOS speaker")
                            try { s.close() } catch (_: Exception) {}
                        }
                    }

                    var firstStatusPacket: JSONObject? = null
                    val bufferedPackets = mutableListOf<JSONObject>()
                    var receivedAnyLine = false
                    var receivedNonAtriLines = 0
                    try {
                        var attempts = 0
                        while (isActive && isCurrentSession(mySession) && attempts < 24) {
                            val line = reader.readLine() ?: break
                            if (line.isBlank()) continue
                            receivedAnyLine = true
                            attempts++
                            val parsed = try { JSONObject(line) } catch (_: Exception) { null }
                            if (parsed != null) {
                                val t = parsed.optString("type")
                                if (t == "status" && (parsed.has("device") || parsed.has("audio") || parsed.has("wifi"))) {
                                    firstStatusPacket = parsed
                                    handshakeDone.set(true)
                                    break
                                } else if (t.isNotBlank()) {
                                    bufferedPackets.add(parsed)
                                } else {
                                    receivedNonAtriLines++
                                }
                            } else {
                                receivedNonAtriLines++
                            }
                        }
                    } finally {
                        handshakeTimeoutJob.cancel()
                    }

                    // If this connect() was superseded by connectRelay()/disconnect(), exit silently!
                    if (!isCurrentSession(mySession) || !isActive) {
                        closeSocket(s, w)
                        return@launch
                    }

                    if (firstStatusPacket == null) {
                        closeSocket(s, w)
                        btLastAttemptFailed.set(true)
                        // An immediate 0-byte EOF before timeout can happen on a real AtriOS speaker
                        // (e.g., zombie RFCOMM slot / MAX_CLIENTS). Treat as transient transport error
                        // so Relay failover or BT retry works instead of falsely rejecting the speaker.
                        if (!receivedAnyLine && !handshakeTimedOut.get()) {
                            eofStreak++
                            if (eofStreak < 3 || failFast) {
                                throw java.io.IOException("RFCOMM closed before handshake (attempt #$eofStreak)")
                            }
                        }
                        if (failFast && trySeamlessRelayFailover(mySession, wasConnected = false)) {
                            return@launch
                        }
                        userDisconnected = true
                        activeDevice = null
                        DebugLogStore.log(
                            "ERR",
                            "BT",
                            "Rejected ${device.name ?: device.address}: no AtriOS status handshake (timedOut=${handshakeTimedOut.get()}, nonAtri=$receivedNonAtriLines, eof=$eofStreak)"
                        )
                        emitConnectionState(mySession, false, "Не колонка AtriOS", null)
                        withContext(Dispatchers.Main) {
                            if (sessionGen.get() == mySession) {
                                onMessage("Устройство «${device.name ?: device.address}» не является колонкой AtriOS (нет рукопожатия)", true)
                            }
                        }
                        return@launch
                    }

                    eofStreak = 0
                    wasConnected = true
                    btLastAttemptFailed.set(false)
                    emitConnectionState(mySession, true, "Подключено: ${device.name ?: device.address}", device)
                    handlePacket(firstStatusPacket)
                    bufferedPackets.forEach { handlePacket(it) }

                    // Remaining initial sync after verified AtriOS handshake
                    writeJson(JSONObject().put("cmd", "get_timers"))
                    writeJson(JSONObject().put("cmd", "get_alarms"))
                    writeJson(JSONObject().put("cmd", "get_relay_info"))

                    while (isActive && isCurrentSession(mySession)) {
                        val line = reader.readLine() ?: break
                        if (line.isBlank()) continue
                        try {
                            handlePacket(JSONObject(line))
                        } catch (_: Exception) {
                            // Ignore malformed frames cleanly
                        }
                    }
                    closeSocket(s, w)
                    if (!isCurrentSession(mySession) || !isActive) return@launch
                    if (trySeamlessRelayFailover(mySession, wasConnected = true)) return@launch
                    DebugLogStore.log("WARN", "BT", "RFCOMM disconnected; auto-reconnecting in 3s")
                    emitConnectionState(mySession, false, "Ищем колонку…", device)
                    delay(3000)
                } catch (e: kotlinx.coroutines.CancellationException) {
                    closeSocket(sock, out)
                    throw e
                } catch (e: Exception) {
                    closeSocket(sock, out)
                    if (!isCurrentSession(mySession) || !isActive) return@launch
                    btLastAttemptFailed.set(true)
                    if (handshakeTimedOut.get()) {
                        if (failFast) {
                            if (trySeamlessRelayFailover(mySession, wasConnected = false)) return@launch
                            return@launch
                        }
                        userDisconnected = true
                        activeDevice = null
                        DebugLogStore.log("ERR", "BT", "Rejected ${device.name ?: device.address}: handshake timed out")
                        emitConnectionState(mySession, false, "Не колонка AtriOS", null)
                        withContext(Dispatchers.Main) {
                            if (sessionGen.get() == mySession) {
                                onMessage("Устройство «${device.name ?: device.address}» не является колонкой AtriOS (нет рукопожатия)", true)
                            }
                        }
                        return@launch
                    }
                    if (trySeamlessRelayFailover(mySession, wasConnected = wasConnected)) return@launch
                    if (failFast) {
                        DebugLogStore.log("INFO", "BT", "BT unavailable on 1st try (${e.message}); switching to Wi-Fi/Relay")
                        return@launch
                    }
                    DebugLogStore.log("WARN", "BT", "RFCOMM error: ${e.message}; retrying in 3.5s")
                    emitConnectionState(mySession, false, "Ищем колонку…", device)
                    delay(3500)
                }
            }
        }
    }

    private suspend fun trySeamlessRelayFailover(session: Long, wasConnected: Boolean): Boolean {
        if (!isCurrentSession(session)) return false
        val gw = relayGateway.trim().trimEnd('/')
        val did = relayDeviceId.trim()
        val tok = relayToken.trim()
        if (!gw.startsWith("https://") || !DEVICE_ID_RE.matches(did) || tok.isEmpty()) {
            return false
        }
        relayActive = true
        // When failing over from an active BT link, keep current connected UI state until Relay
        // confirms offline (avoids false "offline -> online" flicker during BT->Relay handoff).
        relaySpeakerOnline = wasConnected
        startRelayLoop(session, gw, did, tok, keepConnectedOnStart = wasConnected)
        return true
    }

private fun relayDiagnostic(error: Exception): String {
    val message = error.message.orEmpty()
    return when {
        error is UnknownHostException ->
            "DNS cannot resolve relay host. Check VPN DNS, split-tunnel/allowlist, and gateway URL. ${error.message.orEmpty()}"
        error is SocketTimeoutException ->
            "TIMEOUT waiting for relay. Check VPN route, relay reachability, and whether VPN is blocking this app. ${error.message.orEmpty()}"
        error is ConnectException ->
            "CONNECT failed. Check VPN route/server, port, and app VPN exclusion. ${error.message.orEmpty()}"
        error is SSLHandshakeException ->
            "TLS handshake failed. Check VPN MITM/certificates and relay certificate. ${error.message.orEmpty()}"
        error is SecurityException ->
            "PERMISSION/security error. Check app VPN policy and Android permissions. ${error.message.orEmpty()}"
        message.startsWith("HTTP 401") ->
            "AUTH rejected (HTTP 401). Check relay Bearer token; VPN/network is not the proven cause. $message"
        message.startsWith("HTTP 403") ->
            "ACCESS forbidden (HTTP 403). Check relay token, device id, and VPN/IP allowlist. $message"
        message.startsWith("HTTP 404") ->
            "RELAY route/device not found (HTTP 404). Check gateway URL, device id, and relay registration. $message"
        message.startsWith("HTTP 504") || message.startsWith("HTTP 503") || message.startsWith("HTTP 502") ->
            "RELAY upstream unavailable. Check relay server, speaker relay connection, and VPN route. $message"
        message.startsWith("HTTP ") ->
            "RELAY HTTP error. Check relay logs, device id, token, and route. $message"
        else ->
            "UNCLASSIFIED relay error ${error.javaClass.simpleName}: ${message.ifBlank { "no details" }}"
    }
}

    private fun startRelayLoop(
        session: Long,
        cleanUrl: String,
        cleanDid: String,
        cleanTok: String,
        keepConnectedOnStart: Boolean
    ) {
        relayJob?.cancel()
        relayJob = scope.launch(Dispatchers.IO) {
            var initialSynced = false
            var failStreak = 0
            var offlineStreak = 0
            var lastEmittedOnline: Boolean? = if (keepConnectedOnStart) true else null
            var labelNeedsRefresh = keepConnectedOnStart
            if (!keepConnectedOnStart) {
                emitConnectionState(session, false, "Ищем колонку…", null)
            }
            while (isActive && relayActive && isCurrentSession(session)) {
                try {
                    val resp = relayHttpGet("$cleanUrl/relay/v1/app/$cleanDid/status", cleanTok)
                    if (!isCurrentSession(session) || !relayActive) return@launch
                    val st = resp.optJSONObject("status")
                    val online = if (resp.has("online")) {
                        resp.optBoolean("online", false)
                    } else {
                        st != null && st.length() > 0
                    }
                    failStreak = 0

                    if (online) {
                        offlineStreak = 0
                        relaySpeakerOnline = true
                        if (st != null && st.length() > 0) {
                            handlePacket(st)
                        }
                        if (lastEmittedOnline != true || labelNeedsRefresh) {
                            lastEmittedOnline = true
                            labelNeedsRefresh = false
                            emitConnectionState(session, true, "В сети (интернет)", null)
                        }
                        if (!initialSynced) {
                            initialSynced = true
                            DebugLogStore.log("OK", "RELAY", "Connected to $cleanDid (online=true)")
                            sendCommand(JSONObject().put("cmd", "get_timers"))
                            sendCommand(JSONObject().put("cmd", "get_alarms"))
                        }
                        delay(1500)
                    } else {
                        offlineStreak++
                        if (st != null && st.length() > 0) {
                            handlePacket(st)
                        }
                        // Hysteresis: speaker long-polls /relay/v1/device/{id}/poll every ~25s and
                        // rebuilds full status every 10s, so a single online=false poll is often a
                        // transient poll-cycle gap. Require 3 consecutive offline polls when already
                        // online (~6s) or 2 on cold connect (~1.5s) before flipping UI to offline.
                        val offlineThreshold = if (lastEmittedOnline == true) 3 else 2
                        if (offlineStreak >= offlineThreshold) {
                            relaySpeakerOnline = false
                            if (lastEmittedOnline != false) {
                                lastEmittedOnline = false
                                labelNeedsRefresh = false
                                DebugLogStore.log("WARN", "RELAY", "Speaker $cleanDid offline after $offlineStreak polls (hasStatus=${st != null && st.length() > 0})")
                                emitConnectionState(session, false, "Колонка не в сети", null)
                            }
                            delay(4000)
                        } else {
                            DebugLogStore.log("INFO", "RELAY", "Transient online=false (#$offlineStreak/$offlineThreshold) for $cleanDid; rechecking")
                            delay(if (lastEmittedOnline == true) 2000L else 1500L)
                        }
                    }
                } catch (e: kotlinx.coroutines.CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (!isCurrentSession(session) || !relayActive) return@launch
                    failStreak++
                    val waitMs = (2000L * failStreak).coerceAtMost(12000L)
                    DebugLogStore.log("WARN", "RELAY", "Poll hiccup #$failStreak [${relayDiagnostic(e)}]; retry in ${waitMs}ms")
                    if (failStreak >= 4 && lastEmittedOnline != false) {
                        relaySpeakerOnline = false
                        lastEmittedOnline = false
                        labelNeedsRefresh = false
                        emitConnectionState(session, false, "Нет связи с сервером", null)
                    }
                    delay(waitMs)
                }
            }
        }
    }


    fun connectRelay(gatewayUrl: String, deviceId: String, token: String) {
        val cleanUrl = gatewayUrl.trim().trimEnd('/')
        val cleanDid = deviceId.trim()
        val cleanTok = token.trim()
        if (!cleanUrl.startsWith("https://")) {
            onMessage("Только шифрованный HTTPS-адрес шлюза", true)
            return
        }
        if (!DEVICE_ID_RE.matches(cleanDid)) {
            onMessage("Некорректный ID колонки (пройдите настройку по Bluetooth)", true)
            return
        }
        if (cleanTok.isEmpty()) {
            onMessage("Укажите токен доступа к шлюзу", true)
            return
        }
        // If the Relay loop is already actively polling this exact speaker, do NOT tear it down
        // and restart (prevents MainActivity's periodic retry from flickering "Ищем колонку…").
        if (relayActive &&
            relayJob?.isActive == true &&
            !userDisconnected &&
            writer == null &&
            relayGateway == cleanUrl &&
            relayDeviceId == cleanDid &&
            relayToken == cleanTok
        ) {
            return
        }
        val mySession = startNewSession()
        activeDevice = null
        relayGateway = cleanUrl
        relayDeviceId = cleanDid
        relayToken = cleanTok
        relayActive = true
        relaySpeakerOnline = false
        startRelayLoop(mySession, cleanUrl, cleanDid, cleanTok, keepConnectedOnStart = false)
    }

    private val cachedHostIps = java.util.concurrent.ConcurrentHashMap<String, String>()

    private fun openRelayConnection(urlStr: String, forceFreshSocket: Boolean = false): HttpsURLConnection {
        val orig = URL(urlStr)
        val host = orig.host
        // Prefer IPv4: VPN tunnels frequently expose broken IPv6 routes to IPv4-only home relays.
        val targetIp: String = try {
            val addrs = java.net.InetAddress.getAllByName(host)
            val v4 = addrs.firstOrNull { it is java.net.Inet4Address }?.hostAddress
            val picked = v4 ?: addrs.firstOrNull()?.hostAddress
            if (picked != null) cachedHostIps[host] = picked
            picked ?: ""
        } catch (dnsErr: java.net.UnknownHostException) {
            cachedHostIps[host] ?: throw dnsErr
        }
        val conn = if (targetIp.isNotEmpty()) {
            val ipUrl = URL(orig.protocol, targetIp, orig.port, orig.file)
            val c = ipUrl.openConnection() as HttpsURLConnection
            c.setRequestProperty("Host", if (orig.port > 0) "$host:${orig.port}" else host)
            val baseFactory = HttpsURLConnection.getDefaultSSLSocketFactory()
            c.sslSocketFactory = object : javax.net.ssl.SSLSocketFactory() {
                private fun withSni(s: java.net.Socket): java.net.Socket {
                    if (s is javax.net.ssl.SSLSocket) {
                        val params = s.sslParameters
                        params.serverNames = listOf(javax.net.ssl.SNIHostName(host))
                        s.sslParameters = params
                    }
                    return s
                }
                override fun getDefaultCipherSuites(): Array<String> = baseFactory.defaultCipherSuites
                override fun getSupportedCipherSuites(): Array<String> = baseFactory.supportedCipherSuites
                override fun createSocket(s: java.net.Socket, h: String, p: Int, autoClose: Boolean) =
                    withSni(baseFactory.createSocket(s, host, p, autoClose))
                override fun createSocket(h: String, p: Int) = withSni(baseFactory.createSocket(h, p))
                override fun createSocket(h: String, p: Int, lh: java.net.InetAddress, lp: Int) =
                    withSni(baseFactory.createSocket(h, p, lh, lp))
                override fun createSocket(a: java.net.InetAddress, p: Int) = withSni(baseFactory.createSocket(a, p))
                override fun createSocket(a: java.net.InetAddress, p: Int, la: java.net.InetAddress, lp: Int) =
                    withSni(baseFactory.createSocket(a, p, la, lp))
            }
            c.hostnameVerifier = javax.net.ssl.HostnameVerifier { _, session ->
                HttpsURLConnection.getDefaultHostnameVerifier().verify(host, session)
            }
            c
        } else {
            orig.openConnection() as HttpsURLConnection
        }
        if (forceFreshSocket) {
            conn.setRequestProperty("Connection", "close")
        }
        return conn
    }

    private fun relayHttpGet(urlStr: String, token: String): JSONObject {
        var lastErr: Exception? = null
        for (attempt in 0..1) {
            val conn = openRelayConnection(urlStr, forceFreshSocket = attempt > 0).apply {
                requestMethod = "GET"
                connectTimeout = 15_000
                readTimeout = 20_000
                setRequestProperty("Authorization", "Bearer $token")
                setRequestProperty("Accept", "application/json")
            }
            try {
                val code = conn.responseCode
                val stream = if (code in 200..299) conn.inputStream else conn.errorStream
                val body = stream?.bufferedReader(Charsets.UTF_8)?.readText().orEmpty()
                if (code !in 200..299) {
                    throw IllegalStateException("HTTP $code")
                }
                return JSONObject(body)
            } catch (e: java.io.IOException) {
                lastErr = e
                if (attempt == 1) throw e
            } finally {
                conn.disconnect()
            }
        }
        throw lastErr ?: IllegalStateException("relayHttpGet failed")
    }

    private fun relayHttpPost(urlStr: String, token: String, payload: JSONObject): JSONObject {
        val t0 = System.currentTimeMillis()
        DebugLogStore.totalRequests.incrementAndGet()
        val conn = openRelayConnection(urlStr).apply {
            requestMethod = "POST"
            doOutput = true
            connectTimeout = 15_000
            readTimeout = 25_000
            setRequestProperty("Authorization", "Bearer $token")
            setRequestProperty("Content-Type", "application/json; charset=utf-8")
            setRequestProperty("Accept", "application/json")
        }
        try {
            conn.outputStream.use { it.write(payload.toString().toByteArray(Charsets.UTF_8)) }
            val code = conn.responseCode
            val stream = if (code in 200..299) conn.inputStream else conn.errorStream
            val body = stream?.bufferedReader(Charsets.UTF_8)?.readText().orEmpty()
            val dt = System.currentTimeMillis() - t0
            DebugLogStore.recordLatency(dt)
            if (code !in 200..299) {
                val snippet = body.take(160).replace("\n", " ")
                throw IllegalStateException("HTTP $code (${dt}ms) $snippet")
            }
            return JSONObject(body)
        } finally {
            conn.disconnect()
        }
    }

    fun sendCommand(payload: JSONObject) {
        val cmdName = payload.optString("cmd", "")
        val isCoalesceable = cmdName == "set_volume" || cmdName == "set_eq" || cmdName == "ota_status" || cmdName == "ymusic_status"
        val isSilentPoll = cmdName in setOf(
            "get_status", "ymusic_status", "get_timers", "get_alarms", "ota_status",
            "get_relay_info", "atri_plugins", "get_atri_plugins", "ovos_plugins", "ovos_plugins_list", "get_ovos_plugins",
            "get_weather", "get_eq"
        )
        // A timeout leaves the first request's outcome unknown. Repeating these can trigger the action twice.
        val singleAttempt = cmdName in setOf("ymusic_control", "set_timer", "ota_apply", "ota_rollback", "reboot", "audio_test")
        val job = scope.launch(Dispatchers.IO) {
            if (relayActive && writer == null) {
                if (!relaySpeakerOnline) {
                    if (isSilentPoll || isCoalesceable) {
                        return@launch
                    }
                    val now = System.currentTimeMillis()
                    if (now - lastErrorToastMs >= 6000L) {
                        lastErrorToastMs = now
                        withContext(Dispatchers.Main) {
                            onMessage("Колонка сейчас не в сети — проверьте Wi-Fi или Bluetooth", true)
                        }
                    }
                    return@launch
                }
                val tStart = System.currentTimeMillis()
                var lastErr: Exception? = null
                val maxAttempts = if (isSilentPoll || singleAttempt) 1 else if (isCoalesceable) 2 else 3
                for (attempt in 0 until maxAttempts) {
                    try {
                        val url = "$relayGateway/relay/v1/app/$relayDeviceId/cmd"
                        val resp = relayHttpPost(url, relayToken, payload)
                        relaySpeakerOnline = true
                        val dt = System.currentTimeMillis() - tStart
                        val reply = resp.optJSONObject("reply")
                        val rtype = reply?.optString("type", "") ?: ""
                        if (!isSilentPoll) {
                            DebugLogStore.log("OK", "RELAY", "cmd=$cmdName -> 200 (${dt}ms) reply=$rtype")
                        }
                        if (reply != null && rtype != "coalesced") {
                            handlePacket(reply)
                        }
                        val needsImmediateStatus = cmdName in setOf(
                            "ymusic_control", "ymusic_play", "ymusic_seek", "ymusic_wave", "set_volume"
                        )
                        if (needsImmediateStatus && rtype != "status") {
                            try {
                                val statusResp = relayHttpGet("$relayGateway/relay/v1/app/$relayDeviceId/status", relayToken)
                                val st = statusResp.optJSONObject("status")
                                if (st != null && st.length() > 0) {
                                    handlePacket(st)
                                }
                            } catch (ce: kotlinx.coroutines.CancellationException) {
                                throw ce
                            } catch (_: Exception) {
                                // Regular relay poll loop will refresh state shortly
                            }
                        }
                        return@launch
                    } catch (e: kotlinx.coroutines.CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        lastErr = e
                        val msg = e.message ?: e.javaClass.simpleName
                        val isDnsOffline = e is java.net.UnknownHostException || msg.contains("Unable to resolve host")
                        val isRetryable = !isDnsOffline && (msg.contains("HTTP 429") || msg.contains("HTTP 502") ||
                            msg.contains("HTTP 503") || msg.contains("HTTP 504") ||
                            e is java.net.SocketTimeoutException || e is java.io.IOException)
                        if (attempt < maxAttempts - 1 && isRetryable && !isSilentPoll) {
                            val backoffMs = if (msg.contains("HTTP 429")) (450L * (attempt + 1)) else (320L * (attempt + 1))
                            DebugLogStore.log("WARN", "RELAY", "cmd=$cmdName retry #${attempt + 1} in ${backoffMs}ms: $msg")
                            delay(backoffMs)
                        } else {
                            if (!isSilentPoll) {
                                DebugLogStore.log("ERR", "RELAY", "cmd=$cmdName FAILED: $msg")
                            }
                            break
                        }
                    }
                }
                // Don't spam UI snackbars on silent background polls or superseded live slider drags
                if (!isSilentPoll && !isCoalesceable) {
                    val now = System.currentTimeMillis()
                    if (now - lastErrorToastMs >= 6000L) {
                        lastErrorToastMs = now
                        val msg = lastErr?.message.orEmpty()
                        val friendlyMsg = when {
                            msg.contains("HTTP 504") || lastErr is java.net.SocketTimeoutException ->
                                "Колонка не отвечает. Проверьте, что она включена и в сети."
                            lastErr is java.net.UnknownHostException || msg.contains("Unable to resolve host") ->
                                "Нет подключения к интернету."
                            msg.contains("HTTP 502") || msg.contains("HTTP 503") ->
                                "Сервер временно недоступен. Попробуйте чуть позже."
                            msg.contains("HTTP 401") || msg.contains("HTTP 403") ->
                                "Ошибка доступа к шлюзу. Проверьте токен в настройках."
                            else ->
                                "Не удалось выполнить команду. Проверьте соединение с колонкой."
                        }
                        withContext(Dispatchers.Main) {
                            onMessage(friendlyMsg, true)
                        }
                    }
                }
            } else {
                try {
                    writeJson(payload)
                    DebugLogStore.log("INFO", "BT", "tx cmd=$cmdName")
                    if (cmdName == "ymusic_control" || cmdName == "ymusic_play" || cmdName == "ymusic_seek") {
                        writeJson(JSONObject().put("cmd", "ymusic_status"))
                    }
                } catch (e: java.io.IOException) {
                    if (!isSilentPoll && !isCoalesceable) {
                        withContext(Dispatchers.Main) {
                            onMessage("Команда не отправлена по Bluetooth. Проверьте соединение.", true)
                        }
                    }
                }
            }
        }
        if (isCoalesceable) {
            coalescedJobs.put(cmdName, job)?.cancel()
        }
    }

    private suspend fun writeJson(payload: JSONObject) {
        writeMutex.withLock {
            val output = writer ?: throw java.io.IOException("Bluetooth connection closed")
            output.write(payload.toString() + "\n")
            output.flush()
        }
    }

    // ---- Typed command helpers ----

    fun requestStatus() = sendCommand(JSONObject().put("cmd", "get_status"))

    fun requestAtriPlugins() = sendCommand(JSONObject().put("cmd", "get_atri_plugins"))

    fun setAtriPlugin(id: String, enabled: Boolean) = sendCommand(
        JSONObject().put("cmd", "set_atri_plugin").put("id", id).put("enabled", enabled)
    )

    fun setAtriPluginSetting(id: String, key: String, value: String) = sendCommand(
        JSONObject()
            .put("cmd", "set_atri_plugin_setting")
            .put("id", id)
            .put("key", key)
            .put("value", value)
    )

    fun setVolume(volume: Int) = sendCommand(
        JSONObject().put("cmd", "set_volume").put("volume", volume.coerceIn(0, 100))
    )

    fun setMute(mute: Boolean) = sendCommand(
        JSONObject().put("cmd", "set_mute").put("mute", mute)
    )

    fun setEq(enabled: Boolean, preset: String, bands: List<Float>) {
        val arr = JSONArray()
        bands.take(5).forEach { arr.put(it.coerceIn(-12f, 12f).toDouble()) }
        sendCommand(
            JSONObject()
                .put("cmd", "set_eq")
                .put("enabled", enabled)
                .put("preset", preset)
                .put("bands", arr)
        )
    }

    fun audioTest() = sendCommand(JSONObject().put("cmd", "audio_test"))

    fun setScreen(mode: String, state: String? = null, text: String? = null) {
        val obj = JSONObject().put("cmd", "set_screen").put("mode", mode)
        if (!state.isNullOrBlank()) obj.put("state", state)
        if (!text.isNullOrBlank()) obj.put("text", text)
        sendCommand(obj)
    }

    fun setRing(mode: String) = sendCommand(
        JSONObject().put("cmd", "set_ring").put("mode", mode)
    )

    // OTA (#7 contract)
    fun otaStatus() = sendCommand(JSONObject().put("cmd", "ota_status"))

    fun otaCheck() = sendCommand(JSONObject().put("cmd", "ota_check"))

    fun otaApply(reboot: Boolean = true) = sendCommand(
        JSONObject().put("cmd", "ota_apply").put("reboot", reboot)
    )

    fun otaRollback(reboot: Boolean = false) = sendCommand(
        JSONObject().put("cmd", "ota_rollback").put("reboot", reboot)
    )

    // Yandex Music (#30 contract)
    fun ymusicStatus() = sendCommand(JSONObject().put("cmd", "ymusic_status"))

    fun ymusicLogin(token: String) {
        val clean = token.trim().removePrefix("OAuth ").trim()
        directYmToken = clean
        sendCommand(JSONObject().put("cmd", "ymusic_login").put("token", clean))
    }

    fun ymusicLogout() {
        directYmToken = ""
        directYmUid = 0L
        sendCommand(JSONObject().put("cmd", "ymusic_logout"))
    }

    fun ymusicPlay(mode: String, query: String? = null) {
        val obj = JSONObject().put("cmd", "ymusic_play").put("mode", mode)
        if (!query.isNullOrBlank()) obj.put("query", query.trim())
        sendCommand(obj)
    }

    fun ymusicSearch(query: String) {
        searchJob?.cancel()
        val trimmed = query.trim()
        if (trimmed.isEmpty()) {
            scope.launch(Dispatchers.Main) { onYMusicSearchResults(emptyList(), emptyList()) }
            return
        }
        val payload = JSONObject().put("cmd", "ymusic_search").put("query", trimmed)
        sendServerOffloadOrFallback("search", payload)
    }

    fun ymusicOrbs() {
        val payload = JSONObject().put("cmd", "ymusic_orbs")
        sendServerOffloadOrFallback("orbs", payload)
    }

    fun ymusicCollection(force: Boolean = false) {
        val payload = JSONObject().put("cmd", "ymusic_collection")
        sendServerOffloadOrFallback("collection", payload)
    }

    /**
     * Offloads routine Yandex Music catalog/collection metadata queries to the relay server
     * (/relay/v1/app/{deviceId}/ymusic/{op}) so the speaker CPU isn't loaded with UI browsing;
     * transparently falls back to the speaker's cached handler if the server doesn't expose the route yet.
     */
    private fun sendServerOffloadOrFallback(op: String, fallbackCmd: JSONObject) {
        val gw = relayGateway.trim().trimEnd('/')
        val did = relayDeviceId.trim()
        val tok = relayToken.trim()
        if (gw.startsWith("https://") && DEVICE_ID_RE.matches(did) && tok.isNotEmpty()) {
            scope.launch(Dispatchers.IO) {
                val t0 = System.currentTimeMillis()
                try {
                    val resp = relayHttpPost("$gw/relay/v1/app/$did/ymusic/$op", tok, fallbackCmd)
                    val dt = System.currentTimeMillis() - t0
                    val cached = resp.optBoolean("cached", false)
                    val reply = resp.optJSONObject("reply") ?: resp
                    if (reply.has("type")) {
                        DebugLogStore.log("OK", "OFFLOAD", "ymusic/$op (${dt}ms, cache=$cached)")
                        handlePacket(reply)
                        return@launch
                    }
                } catch (e: Exception) {
                    DebugLogStore.log("WARN", "OFFLOAD", "ymusic/$op fallback to speaker: ${e.message}")
                }
                sendCommand(fallbackCmd)
            }
        } else {
            sendCommand(fallbackCmd)
        }
    }

    fun ymusicControl(action: String) = sendCommand(
        JSONObject().put("cmd", "ymusic_control").put("action", action)
    )

    fun ymusicSeek(positionMs: Long, trackId: String, seekId: String) = sendCommand(
        JSONObject().put("cmd", "ymusic_seek").put("position_ms", positionMs.coerceAtLeast(0L))
            .put("track_id", trackId).put("seek_id", seekId)
    )

    fun setYnisonEnabled(enabled: Boolean) = sendCommand(
        JSONObject().put("cmd", "set_ynison_enabled").put("enabled", enabled)
    )

    fun setSileroVad(enabled: Boolean) = sendCommand(
        JSONObject().put("cmd", "set_silero_vad").put("enabled", enabled)
    )

    fun clearAiMemory() = sendCommand(
        JSONObject().put("cmd", "clear_ai_memory")
    )

    // Timers (#10 contract)
    fun getTimers() = sendCommand(JSONObject().put("cmd", "get_timers"))

    fun setTimer(secs: Int) = sendCommand(
        JSONObject().put("cmd", "set_timer").put("secs", secs.coerceIn(1, 86400))
    )

    fun cancelTimers(id: Int? = null) {
        val obj = JSONObject().put("cmd", "cancel_timers")
        if (id != null) obj.put("id", id)
        sendCommand(obj)
    }

    // Alarms (#10 contract)
    fun getAlarms() = sendCommand(JSONObject().put("cmd", "get_alarms"))

    fun getAlertSounds() = sendCommand(JSONObject().put("cmd", "get_alert_sounds"))

    fun setAlertSound(target: String, sound: String) = sendCommand(
        JSONObject().put("cmd", "set_alert_sound").put("target", target).put("sound", sound)
    )

    fun previewAlertSound(sound: String) = sendCommand(
        JSONObject().put("cmd", "preview_alert_sound").put("sound", sound)
    )

    fun setAlarm(hour: Int, minute: Int, enabled: Boolean = true) = sendCommand(
        JSONObject()
            .put("cmd", "set_alarm")
            .put("hour", hour.coerceIn(0, 23))
            .put("minute", minute.coerceIn(0, 59))
            .put("enabled", enabled)
    )

    fun cancelAlarms(id: Int? = null) {
        val obj = JSONObject().put("cmd", "cancel_alarms")
        if (id != null) obj.put("id", id)
        sendCommand(obj)
    }

    // Time & Timezone (#10 contract)
    fun ntpSync() = sendCommand(JSONObject().put("cmd", "ntp_sync"))

    fun setTimezone(tz: String) = sendCommand(
        JSONObject().put("cmd", "set_timezone").put("tz", tz.trim())
    )

    // Bluetooth (#10 contract)
    fun btPair(seconds: Int = 120) = sendCommand(
        JSONObject().put("cmd", "bt_pair").put("seconds", seconds.coerceIn(10, 300))
    )

    fun btHide() = sendCommand(JSONObject().put("cmd", "bt_hide"))

    fun btUnpair(mac: String) = sendCommand(
        JSONObject().put("cmd", "bt_unpair").put("mac", mac)
    )

    fun setBtSpeakerMode(enabled: Boolean) = sendCommand(
        JSONObject().put("cmd", "bt_speaker").put("enabled", enabled)
    )

    // AI & Qwen3-TTS (#10 contract)
    fun setRoom(name: String) = sendCommand(
        JSONObject().put("cmd", "set_room").put("room", name)
    )

    fun setWeather(settings: WeatherSettings) {
        val options = JSONObject()
        WeatherOption.entries.forEach { options.put(it.key, it in settings.options) }
        sendCommand(JSONObject().put("cmd", "set_weather").put("city", settings.city).put("options", options))
    }

    fun getWeather() = sendCommand(JSONObject().put("cmd", "get_weather"))

    fun setMusicQuality(quality: MusicQuality) = sendCommand(
        JSONObject().put("cmd", "set_music_quality").put("quality", quality.id)
    )

    fun setVoicePreferences(values: Map<VoicePreference, Boolean>) {
        val preferences = JSONObject()
        values.forEach { (preference, enabled) -> preferences.put(preference.key, enabled) }
        sendCommand(JSONObject()
            .put("cmd", "set_voice_preferences")
            .put("preferences", preferences))
    }

    fun setAi(
        enabled: Boolean? = null,
        mode: String? = null,
        server: String? = null,
        wakeWord: String? = null,
        ttsVoice: String? = null,
        ttsEmotion: String? = null
    ) {
        val obj = JSONObject().put("cmd", "set_ai")
        if (enabled != null) obj.put("enabled", enabled)
        if (!mode.isNullOrBlank()) obj.put("mode", mode)
        if (server != null) obj.put("server", server.trim())
        if (wakeWord != null) obj.put("wake_word", wakeWord.trim())
        if (!ttsVoice.isNullOrBlank()) obj.put("tts_voice", ttsVoice.trim())
        if (!ttsEmotion.isNullOrBlank()) obj.put("tts_emotion", ttsEmotion.trim())
        sendCommand(obj)
    }

    // Wi-Fi & System
    fun wifiConnect(ssid: String, psk: String) = sendCommand(
        JSONObject().put("cmd", "wifi_connect").put("ssid", ssid).put("psk", psk)
    )

    fun reboot() = sendCommand(JSONObject().put("cmd", "reboot"))

    fun disconnect(silent: Boolean = false) {
        val mySession = sessionGen.incrementAndGet()
        userDisconnected = true
        relayActive = false
        relaySpeakerOnline = false
        relayJob?.cancel()
        relayJob = null
        readJob?.cancel()
        readJob = null
        searchJob?.cancel()
        searchJob = null
        coalescedJobs.values.forEach { it.cancel() }
        coalescedJobs.clear()
        activeDevice = null
        termSid = ""
        termSharedKey = null
        termPhonePubHex = ""
        termPhonePriv = null
        termInitInFlight = false
        pendingTermCommand = null
        closeQuietly()
        if (!silent) {
            scope.launch(Dispatchers.Main) {
                if (sessionGen.get() == mySession) {
                    onTermE2eeState(false, "E2EE не подключён (X25519 + ChaCha20)")
                    onConnectionState(false, "Не подключено", null)
                }
            }
        }
    }

    private fun closeSocket(sock: BluetoothSocket?, out: OutputStreamWriter?) {
        try { out?.close() } catch (_: Exception) {}
        try { sock?.close() } catch (_: Exception) {}
        if (sock != null && socket === sock) socket = null
        if (out != null && writer === out) writer = null
    }

    private fun closeQuietly() {
        val w = writer
        val s = socket
        writer = null
        socket = null
        try { w?.close() } catch (_: Exception) {}
        try { s?.close() } catch (_: Exception) {}
    }

    private suspend fun handlePacket(json: JSONObject) {
        when (json.optString("type")) {
            "atri_plugins", "ovos_plugins" -> {
                val available = json.optBoolean("available", false)
                val plugins = AtriPluginInfo.fromJsonArray(json.optJSONArray("plugins"))
                withContext(Dispatchers.Main) { onAtriPluginsUpdate(available, plugins) }
            }
            "status" -> {
                val dev = json.optJSONObject("device") ?: JSONObject()
                val mem = dev.optJSONObject("memory") ?: JSONObject()
                val audio = json.optJSONObject("audio") ?: JSONObject()
                val wifi = json.optJSONObject("wifi") ?: JSONObject()
                val bt = json.optJSONObject("bluetooth") ?: JSONObject()
                val buttons = json.optJSONObject("buttons") ?: JSONObject()
                val pairedArr: JSONArray = bt.optJSONArray("paired_devices") ?: JSONArray()
                val paired = buildList {
                    for (i in 0 until pairedArr.length()) add(pairedArr.optString(i))
                }
                val model = dev.optString("model", "AtriOS Speaker")
                val codename = dev.optString("codename", "")
                val caps = DeviceCapabilities.infer(
                    codename = codename,
                    model = model,
                    explicit = dev.optJSONObject("capabilities")
                )
                val ota = OtaStatus.fromJson(json.optJSONObject("ota"))
                val ai = AiStatus.fromJson(json.optJSONObject("ai"))
                val vqe = VqeStatus.fromJson(json.optJSONObject("vqe"))
                val eq = EqStatus.fromJson(json.optJSONObject("eq"))
                val ymusic = YMusicStatus.fromJson(json.optJSONObject("ymusic"))
                val status = SpeakerStatus(
                    model = model,
                    codename = codename,
                    rev = dev.optString("rev", ""),
                    soc = dev.optString("soc", ""),
                    arch = dev.optString("arch", ""),
                    os = dev.optString("os", "AtriOS"),
                    fwVersion = dev.optString("fw_version", ota.currentVersion),
                    kernel = dev.optString("kernel", ""),
                    localTime = dev.optString("local_time", ""),
                    timezone = dev.optString("timezone", "UTC"),
                    cpuTemp = dev.optDouble("cpu_temperature", 0.0),
                    lux = if (dev.isNull("lux")) null else dev.optInt("lux"),
                    memUsedMb = mem.optInt("used_mb", 0),
                    memTotalMb = mem.optInt("total_mb", 0),
                    uptimeSec = dev.optInt("uptime_seconds", 0),
                    volume = audio.optInt("volume", 60),
                    mute = audio.optBoolean("mute", false),
                    speakersDesc = audio.optString("speakers", ""),
                    micMuted = buttons.optBoolean("mic_muted", false),
                    actionPressed = buttons.optBoolean("action_pressed", false),
                    screenMode = json.optString("screen_mode", "clock"),
                    ringMode = json.optString("ring_mode", "rainbow"),
                    wifiConnected = wifi.optBoolean("connected", false),
                    wifiSsid = wifi.optString("ssid", ""),
                    wifiIp = wifi.optString("ip", ""),
                    btSpeakerMode = bt.optBoolean("is_speaker_mode", false),
                    btHidden = bt.optBoolean("hidden", false),
                    btAvailable = bt.optBoolean("available", bt.has("adapter")),
                    btDiscoverable = bt.optBoolean("discoverable", false),
                    btPairRemainingSec = bt.optInt("pair_remaining_sec", 0),
                    pairedDevices = paired,
                    ai = ai,
                    musicQuality = MusicQuality.entries.firstOrNull { it.id == json.optString("music_quality") },
                    room = json.optString("room").takeIf { json.has("room") },
                    weather = json.optJSONObject("weather")?.let { WeatherSettings.fromJson(it) },
                    vqe = vqe,
                    eq = eq,
                    ota = ota,
                    ymusic = ymusic,
                    capabilities = caps
                )
                withContext(Dispatchers.Main) { onStatus(status) }
            }
            "mute_response" -> {
                if (json.has("volume")) {
                    val volume = json.optInt("volume")
                    withContext(Dispatchers.Main) { onVolumePush(volume, volume == 0) }
                } else {
                    requestStatus()
                }
            }
            "volume_change", "volume_response" -> {
                val vol = json.optInt("volume", 60)
                val mute = json.optBoolean("mute", vol == 0)
                withContext(Dispatchers.Main) { onVolumePush(vol, mute) }
            }
            "buttons_change" -> {
                val ap = json.optBoolean("action_pressed", false)
                val mm = json.optBoolean("mic_muted", false)
                withContext(Dispatchers.Main) { onButtonsPush(ap, mm) }
            }
            "ota_status", "ota_check_response", "ota_apply_response", "ota_rollback_response" -> {
                val otaObj = json.optJSONObject("ota")
                val msg = json.optString("message", "")
                val ok = json.optBoolean("success", true)
                withContext(Dispatchers.Main) {
                    if (otaObj != null) onOtaUpdate(OtaStatus.fromJson(otaObj))
                    if (msg.isNotBlank() && json.optString("type") != "ota_status") {
                        onMessage(msg, !ok)
                    }
                }
            }
            "ymusic_search_response" -> {
                val tracks = YMusicTrack.fromJsonArray(json.optJSONArray("tracks"))
                val albums = YMusicAlbum.fromJsonArray(json.optJSONArray("albums"))
                withContext(Dispatchers.Main) {
                    onYMusicSearchResults(tracks, albums)
                }
            }
            "ymusic_orbs_response" -> {
                val orbs = YMusicOrb.fromJsonArray(json.optJSONArray("orbs"))
                withContext(Dispatchers.Main) {
                    onYMusicOrbsUpdate(orbs)
                }
            }
            "ymusic_collection_response" -> {
                val colObj = json.optJSONObject("collection")
                if (colObj != null) {
                    val col = YMusicCollection.fromJson(colObj)
                    withContext(Dispatchers.Main) {
                        onYMusicCollectionUpdate(col)
                    }
                }
            }
            "ymusic_status", "ymusic_login_response", "ymusic_logout_response",
            "ymusic_play_response", "ymusic_control_response", "ymusic_seek_response" -> {
                val ymObj = json.optJSONObject("ymusic")
                val msg = json.optString("message", "")
                val ok = json.optBoolean("success", true)
                withContext(Dispatchers.Main) {
                    if (ymObj != null) onYMusicUpdate(YMusicStatus.fromJson(ymObj))
                    if (!ok && json.optString("type") == "ymusic_seek_response") {
                        onYMusicSeekRejected(json.optString("seek_id"))
                    }
                    if (msg.isNotBlank() && json.optString("type") != "ymusic_status") {
                        onMessage(msg, !ok)
                    }
                }
            }
            "timers_response" -> {
                val timers = TimerItem.fromJsonArray(json.optJSONArray("timers"))
                val msg = json.optString("message", "")
                val ok = json.optBoolean("success", true)
                withContext(Dispatchers.Main) {
                    onTimersUpdate(timers)
                    if (msg.isNotBlank()) onMessage(msg, !ok)
                }
            }
            "alarms_response" -> {
                val alarms = AlarmItem.fromJsonArray(json.optJSONArray("alarms"))
                val msg = json.optString("message", "")
                val ok = json.optBoolean("success", true)
                withContext(Dispatchers.Main) {
                    onAlarmsUpdate(alarms)
                    if (msg.isNotBlank()) onMessage(msg, !ok)
                }
            }
            "alert_sounds" -> {
                val alarmSound = json.optString("alarm_sound", "sunrise_chimes")
                val timerSound = json.optString("timer_sound", "crystal_pulse")
                val arr = json.optJSONArray("sounds")
                val list = buildList {
                    if (arr != null) {
                        for (i in 0 until arr.length()) {
                            val item = arr.optJSONObject(i) ?: continue
                            val id = item.optString("id")
                            val name = item.optString("name", id)
                            if (id.isNotBlank()) add(id to name)
                        }
                    }
                }
                withContext(Dispatchers.Main) {
                    onAlertSoundsUpdate(alarmSound, timerSound, list)
                }
            }
            "weather_forecast" -> {
                val forecast = json.optString("forecast")
                withContext(Dispatchers.Main) { onWeatherForecast(forecast) }
            }
            "action_response" -> {
                val msg = json.optString("message", "")
                val ok = json.optBoolean("success", true)
                val hasSpeakerMode = json.has("is_speaker_mode")
                val speakerMode = json.optBoolean("is_speaker_mode", false)
                withContext(Dispatchers.Main) {
                    if (hasSpeakerMode) onBtSpeakerPush(speakerMode)
                    if (msg.isNotBlank()) onMessage(msg, !ok)
                }
            }
            "term_e2ee_init_response" -> {
                termInitInFlight = false
                val sid = json.optString("sid", "").trim()
                val spkPubHex = json.optString("pub", "").trim()
                val did = json.optString("device_id", "").trim()
                val idPubB64 = json.optString("identity_pub", "").trim()
                val sigB64 = json.optString("sig", "").trim()
                val priv = termPhonePriv
                val clientPub = termPhonePubHex
                val clientNonce = termClientNonceHex
                if (sid.isNotEmpty() && spkPubHex.length == 64 && priv != null) {
                    try {
                        // 1. Fail-closed: require signed station identity (prevents active relay MITM!)
                        if (did.isEmpty() || idPubB64.isEmpty() || sigB64.isEmpty()) {
                            throw SecurityException("Станция не прислала подпись (обновите прошивку до v1.16+)")
                        }
                        val transcript = "atrios-term-e2ee-v2|$did|$sid|$clientPub|$clientNonce|$spkPubHex"
                        if (!E2eeCrypto.verifyEcdsaP256(idPubB64, transcript.toByteArray(Charsets.UTF_8), sigB64)) {
                            throw SecurityException("Неверная ECDSA-подпись станции (возможна атака MITM)")
                        }
                        // 2. Identity pinning + target binding:
                        // Over Relay, strictly verify signed device_id matches the selected relayDeviceId
                        // so a rogue relay cannot redirect commands to a different pinned station!
                        val pinned = onLoadPinnedStationKey(did)
                        if (isRelayActive()) {
                            val expectedDid = relayDeviceId.trim()
                            if (expectedDid.isEmpty() || did != expectedDid) {
                                throw SecurityException("КРИТИЧНО: ответ от другой станции ($did != $expectedDid)!")
                            }
                            if (pinned.isBlank()) {
                                throw SecurityException("Ключ станции не подтверждён — подключитесь 1 раз по Bluetooth для привязки ключа")
                            }
                            if (pinned != idPubB64) {
                                throw SecurityException("КРИТИЧНО: ключ станции не совпадает с закреплённым (MITM)!")
                            }
                        } else {
                            if (pinned.isBlank()) {
                                onPinStationKey(did, idPubB64)
                                DebugLogStore.log("OK", "E2EE", "Pinned station ECDSA P-256 identity key over trusted local BT ($did)")
                            } else if (pinned != idPubB64) {
                                throw SecurityException("Ключ станции изменился — проверьте устройство!")
                            }
                        }
                        // 3. X25519 key agreement + reject all-zero low-order shared secret
                        val spkPub = E2eeCrypto.hexDecode(spkPubHex)
                        val shared = E2eeCrypto.x25519(priv, spkPub)
                        if (E2eeCrypto.isAllZero(shared)) {
                            throw SecurityException("Отклонён небезопасный X25519 ключ (all-zero)")
                        }
                        termSharedKey = shared
                        termSid = sid
                        DebugLogStore.log("OK", "E2EE", "Authenticated ECDSA+X25519 handshake complete (sid=${sid.take(8)}…)")
                        val queued = pendingTermCommand
                        pendingTermCommand = null
                        withContext(Dispatchers.Main) {
                            onTermE2eeState(true, "E2EE подтверждён (ECDSA P-256 + X25519, sid=${sid.take(6)})")
                        }
                        if (!queued.isNullOrBlank()) {
                            termE2eeExec(queued)
                        }
                    } catch (e: Exception) {
                        pendingTermCommand = null
                        termSharedKey = null
                        termSid = ""
                        DebugLogStore.log("ERR", "E2EE", "Handshake rejected: ${e.message}")
                        withContext(Dispatchers.Main) {
                            onTermE2eeState(false, "Ошибка E2EE: ${e.message}")
                        }
                    }
                }
            }
            "term_e2ee_response" -> {
                val shared = termSharedKey
                val ivHex = json.optString("iv", "")
                val ctHex = json.optString("ct", "")
                val macHex = json.optString("mac", "")
                if (shared != null && ivHex.length == 24 && macHex.length == 64) {
                    try {
                        val pt = E2eeCrypto.decrypt(
                            shared,
                            E2eeCrypto.hexDecode(ivHex),
                            E2eeCrypto.hexDecode(ctHex),
                            E2eeCrypto.hexDecode(macHex)
                        )
                        val text = String(pt, Charsets.UTF_8)
                        DebugLogStore.log("OK", "E2EE", "rx decrypted ${pt.size}B output")
                        withContext(Dispatchers.Main) { onTermE2eeOutput(text) }
                    } catch (e: Exception) {
                        DebugLogStore.log("ERR", "E2EE", "MAC/decrypt failed: ${e.message}")
                        withContext(Dispatchers.Main) { onTermE2eeOutput("[E2EE ERROR] ${e.message}") }
                    }
                }
            }
            "relay_info" -> {
                val did = json.optString("device_id", "").trim()
                val gw = json.optString("gateway", "").trim().trimEnd('/')
                val tok = json.optString("token", "").trim()
                val idPub = json.optString("e2ee_identity_pub", "").trim()
                if (!isRelayActive() && did.isNotEmpty() && idPub.isNotEmpty()) {
                    if (onLoadPinnedStationKey(did).isBlank()) {
                        onPinStationKey(did, idPub)
                        DebugLogStore.log("OK", "E2EE", "Auto-pinned station ECDSA key over local BT ($did)")
                    }
                }
                if (did.isNotEmpty()) {
                    if (gw.startsWith("https://")) relayGateway = gw
                    relayDeviceId = did
                    if (tok.isNotEmpty()) relayToken = tok
                    withContext(Dispatchers.Main) {
                        onRelayInfo(did, gw, tok)
                    }
                }
            }
            "error" -> {
                val msg = json.optString("message").ifBlank { json.optString("error", "Ошибка команды") }
                // Gracefully translate unknown commands from older firmware
                val friendly = if (msg.startsWith("Unknown command:", ignoreCase = true)) {
                    val cmdName = msg.substringAfter(":").trim()
                    "Команда «$cmdName» не поддерживается текущей прошивкой колонки"
                } else {
                    msg
                }
                withContext(Dispatchers.Main) { onMessage(friendly, true) }
            }
        }
    }
}
