package com.leftymods.atrios.model

import org.json.JSONArray
import org.json.JSONObject

data class AtriPluginInfo(
    val id: String,
    val name: String,
    val version: String,
    val capabilities: List<String>,
    val enabled: Boolean,
    val running: Boolean = false,
    val ready: Boolean = false,
    val restarts: Int = 0,
    val lastError: String = "",
    val settings: Map<String, String> = emptyMap(),
    val settingSchema: List<PluginSettingInfo> = emptyList()
) {
    companion object {
        fun fromJsonArray(array: JSONArray?): List<AtriPluginInfo> {
            if (array == null) return emptyList()
            return buildList {
                for (index in 0 until array.length()) {
                    val item = array.optJSONObject(index) ?: continue
                    val id = item.optString("id").trim()
                    if (id.isEmpty()) continue
                    val caps = item.optJSONArray("capabilities") ?: JSONArray()
                    val schema = item.optJSONArray("setting_schema") ?: JSONArray()
                    val cfgObj = item.optJSONObject("settings")
                    val cfgMap = buildMap {
                        if (cfgObj != null) {
                            val keys = cfgObj.keys()
                            while (keys.hasNext()) {
                                val k = keys.next()
                                put(k, cfgObj.opt(k)?.toString() ?: "")
                            }
                        }
                    }
                    add(AtriPluginInfo(
                        id = id,
                        name = item.optString("name", id),
                        version = item.optString("version"),
                        capabilities = buildList {
                            for (i in 0 until caps.length()) {
                                val cap = caps.optString(i).trim()
                                if (cap.isNotEmpty()) add(cap)
                            }
                        },
                        enabled = item.optBoolean("enabled", false),
                        running = item.optBoolean("running", false),
                        ready = item.optBoolean("ready", false),
                        restarts = item.optInt("restarts", 0),
                        lastError = item.optString("last_error", "").trim(),
                        settings = cfgMap,
                        settingSchema = buildList {
                            for (i in 0 until schema.length()) {
                                val entry = schema.optJSONObject(i) ?: continue
                                val key = entry.optString("key").trim()
                                if (key.isEmpty()) continue
                                val choices = entry.optJSONArray("choices") ?: JSONArray()
                                add(PluginSettingInfo(
                                    key = key,
                                    label = entry.optString("label", key),
                                    description = entry.optString("description", ""),
                                    kind = entry.optString("kind", "text"),
                                    defaultValue = entry.opt("default")?.toString() ?: "",
                                    min = if (entry.has("min")) entry.optInt("min") else null,
                                    max = if (entry.has("max")) entry.optInt("max") else null,
                                    maxLength = if (entry.has("max_length")) entry.optInt("max_length") else null,
                                    secret = entry.optBoolean("secret", false),
                                    choices = buildList {
                                        for (choiceIndex in 0 until choices.length()) {
                                            val choice = choices.optJSONObject(choiceIndex) ?: continue
                                            val value = choice.optString("value")
                                            if (value.isNotEmpty()) add(PluginSettingChoice(value, choice.optString("label", value)))
                                        }
                                    }
                                ))
                            }
                        }
                    ))
                }
            }
        }
    }
}

data class PluginSettingInfo(
    val key: String,
    val label: String,
    val description: String,
    val kind: String,
    val defaultValue: String,
    val min: Int?,
    val max: Int?,
    val maxLength: Int?,
    val secret: Boolean,
    val choices: List<PluginSettingChoice>
)

data class PluginSettingChoice(val value: String, val label: String)

data class DeviceCapabilities(
    val hasLedMatrix: Boolean = true,
    val hasRgbRing: Boolean = true,
    val hasLuxSensor: Boolean = true,
    val hasBluetoothSpeaker: Boolean = true,
    val hasLocalAi: Boolean = true
) {
    companion object {
        fun infer(codename: String, model: String, explicit: JSONObject? = null): DeviceCapabilities {
            val id = "${codename.lowercase()} ${model.lowercase()}"
            val defaultMatrix = when {
                id.contains("mini") && !id.contains("clock") -> false
                id.contains("lite") -> false
                else -> true
            }
            val defaultLux = !id.contains("lite")
            if (explicit == null) {
                return DeviceCapabilities(
                    hasLedMatrix = defaultMatrix,
                    hasRgbRing = true,
                    hasLuxSensor = defaultLux,
                    hasBluetoothSpeaker = true,
                    hasLocalAi = true
                )
            }
            return DeviceCapabilities(
                hasLedMatrix = explicit.optBoolean("led_matrix", defaultMatrix),
                hasRgbRing = explicit.optBoolean("rgb_ring", true),
                hasLuxSensor = explicit.optBoolean("lux_sensor", defaultLux),
                hasBluetoothSpeaker = explicit.optBoolean("bt_speaker", true),
                hasLocalAi = explicit.optBoolean("local_ai", true)
            )
        }
    }
}

data class SavedSpeaker(
    val mac: String,
    val name: String,
    val model: String = "AtriOS Speaker",
    val codename: String = "",
    val fwVersion: String = "",
    val lastSeenTs: Long = 0L
) {
    fun toJson(): JSONObject = JSONObject()
        .put("mac", mac)
        .put("name", name)
        .put("model", model)
        .put("codename", codename)
        .put("fw_version", fwVersion)
        .put("last_seen_ts", lastSeenTs)

    companion object {
        fun fromJson(obj: JSONObject): SavedSpeaker? {
            val mac = obj.optString("mac", "").trim()
            if (mac.isEmpty()) return null
            return SavedSpeaker(
                mac = mac,
                name = obj.optString("name", mac),
                model = obj.optString("model", "AtriOS Speaker"),
                codename = obj.optString("codename", ""),
                fwVersion = obj.optString("fw_version", ""),
                lastSeenTs = obj.optLong("last_seen_ts", 0L)
            )
        }
    }
}

data class OtaStatus(
    val state: String = "idle",
    val currentVersion: String = "",
    val latestVersion: String? = null,
    val latestTag: String? = null,
    val updateAvailable: Boolean = false,
    val progress: Int = 0,
    val stage: String = "idle",
    val message: String = "",
    val error: String? = null,
    val changelog: String = "",
    val assetSize: Long = 0L,
    val downloadedBytes: Long = 0L,
    val rollbackAvailable: Boolean = false,
    val lastCheckTs: Long = 0L,
    val updatedTs: Long = 0L,
    val rebootRequired: Boolean = false
) {
    val isBusy: Boolean
        get() = state in setOf("checking", "downloading", "verifying", "installing", "rolling_back")

    companion object {
        fun fromJson(obj: JSONObject?): OtaStatus {
            if (obj == null) return OtaStatus()
            return OtaStatus(
                state = obj.optString("state", "idle"),
                currentVersion = obj.optString("current_version", ""),
                latestVersion = if (obj.isNull("latest_version")) null else obj.optString("latest_version").ifBlank { null },
                latestTag = if (obj.isNull("latest_tag")) null else obj.optString("latest_tag").ifBlank { null },
                updateAvailable = obj.optBoolean("update_available", false),
                progress = obj.optInt("progress", 0).coerceIn(0, 100),
                stage = obj.optString("stage", "idle"),
                message = obj.optString("message", ""),
                error = if (obj.isNull("error")) null else obj.optString("error").ifBlank { null },
                changelog = obj.optString("changelog", ""),
                assetSize = obj.optLong("asset_size", 0L),
                downloadedBytes = obj.optLong("downloaded_bytes", 0L),
                rollbackAvailable = obj.optBoolean("rollback_available", false),
                lastCheckTs = obj.optLong("last_check_ts", 0L),
                updatedTs = obj.optLong("updated_ts", 0L),
                rebootRequired = obj.optBoolean("reboot_required", false)
            )
        }
    }
}

data class TimerItem(
    val id: Int,
    val fireAt: Long = 0L,
    val totalSecs: Int = 0,
    val remainingSecs: Int = 0
) {
    companion object {
        fun fromJsonArray(arr: JSONArray?): List<TimerItem> {
            if (arr == null) return emptyList()
            return buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    add(
                        TimerItem(
                            id = o.optInt("id", i + 1),
                            fireAt = o.optLong("fire_at", 0L),
                            totalSecs = o.optInt("total_secs", 0),
                            remainingSecs = o.optInt("remaining_secs", 0)
                        )
                    )
                }
            }
        }
    }
}

data class AlarmItem(
    val id: Int,
    val hour: Int,
    val minute: Int,
    val enabled: Boolean = true
) {
    val formattedTime: String
        get() = "%02d:%02d".format(hour.coerceIn(0, 23), minute.coerceIn(0, 59))

    companion object {
        fun fromJsonArray(arr: JSONArray?): List<AlarmItem> {
            if (arr == null) return emptyList()
            return buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    add(
                        AlarmItem(
                            id = o.optInt("id", i + 1),
                            hour = o.optInt("hour", 7),
                            minute = o.optInt("minute", 0),
                            enabled = o.optBoolean("enabled", true)
                        )
                    )
                }
            }
        }
    }
}

enum class VoicePreference(val key: String) {
    ACTIVATION_CHIME("activation_chime"),
    CONTINUOUS_DIALOG("continuous_dialog"),
    QUIET_REPLY("quiet_reply"),
    ADAPTIVE_REPLY_VOLUME("adaptive_reply_volume"),
    QUICK_MEDIA("quick_media"),
    QUICK_TRACKS("quick_tracks"),
    QUICK_FAVORITES("quick_favorites"),
    QUICK_VOLUME("quick_volume"),
    QUICK_BLUETOOTH("quick_bluetooth")
}

data class SileroVadStatus(
    val enabled: Boolean = true,
    val active: Boolean = false,
    val modelPresent: Boolean = false,
    val lastHopUs: Long = 0L,
    val avgHopUs: Long = 0L
) {
    companion object {
        fun fromJson(obj: JSONObject?): SileroVadStatus? {
            if (obj == null) return null
            return SileroVadStatus(
                enabled = obj.optBoolean("enabled", true),
                active = obj.optBoolean("active", false),
                modelPresent = obj.optBoolean("model_present", false),
                lastHopUs = obj.optLong("last_hop_us", 0L),
                avgHopUs = obj.optLong("avg_hop_us", 0L)
            )
        }
    }
}

data class AiMemoryStatus(
    val count: Int = 0,
    val maxEntries: Int = 256,
    val primaryOk: Boolean = false,
    val backupOk: Boolean = false,
    val encrypted: Boolean = true,
    val serverSync: Boolean = false
) {
    companion object {
        fun fromJson(obj: JSONObject?): AiMemoryStatus? {
            if (obj == null) return null
            return AiMemoryStatus(
                count = obj.optInt("count", 0),
                maxEntries = obj.optInt("max_entries", 256),
                primaryOk = obj.optBoolean("primary_ok", false),
                backupOk = obj.optBoolean("backup_ok", false),
                encrypted = obj.optBoolean("encrypted", true),
                serverSync = obj.optBoolean("server_sync", false)
            )
        }
    }
}

data class AiStatus(
    val enabled: Boolean = false,
    val mode: String = "hybrid",
    val server: String = "",
    val wakeWord: String = "Atri",
    val ttsVoice: String = "serena",
    val ttsEmotion: String = "neutral",
    val state: String = "disabled",
    val lastAsr: String = "",
    val lastAnswer: String = "",
    val error: String = "",
    val voicePreferences: Map<VoicePreference, Boolean>? = null,
    val sileroVad: SileroVadStatus? = null,
    val aiMemory: AiMemoryStatus? = null
) {
    companion object {
        val MODES: List<Pair<String, String>> = listOf(
            "local" to "Локальный (офлайн)",
            "remote" to "GPU-сервер",
            "hybrid" to "Гибрид"
        )

        val QWEN3_VOICES: List<String> = listOf(
            "serena",
            "vivian",
            "aiden",
            "ryan",
            "sohee",
            "ono_anna",
            "dylan",
            "eric",
            "uncle_fu"
        )

        val QWEN3_EMOTIONS: List<Pair<String, String>> = listOf(
            "neutral" to "Нейтральный",
            "happy" to "Радостный",
            "sad" to "Грустный",
            "serious" to "Серьёзный",
            "whisper" to "Шёпот",
            "shout" to "Громко",
            "angry" to "Сердитый",
            "excited" to "Воодушевлённый",
            "surprised" to "Удивлённый"
        )

        fun fromJson(obj: JSONObject?): AiStatus {
            if (obj == null) return AiStatus()
            return AiStatus(
                enabled = obj.optBoolean("enabled", false),
                mode = obj.optString("mode", "hybrid").ifBlank { "hybrid" },
                server = obj.optString("server", ""),
                wakeWord = obj.optString("wake_word", "Atri"),
                ttsVoice = obj.optString("tts_voice", "serena").ifBlank { "serena" },
                ttsEmotion = obj.optString("tts_emotion", "neutral").ifBlank { "neutral" },
                state = obj.optString("state", "disabled"),
                lastAsr = obj.optString("last_asr", ""),
                lastAnswer = obj.optString("last_answer", ""),
                error = obj.optString("error", ""),
                voicePreferences = obj.optJSONObject("voice_preferences")?.let { prefs ->
                    buildMap {
                        VoicePreference.entries.forEach { preference ->
                            (prefs.opt(preference.key) as? Boolean)?.let { put(preference, it) }
                        }
                    }
                },
                sileroVad = SileroVadStatus.fromJson(obj.optJSONObject("silero_vad")),
                aiMemory = AiMemoryStatus.fromJson(obj.optJSONObject("ai_memory"))
            )
        }
    }
}


data class EqStatus(
    val enabled: Boolean = false,
    val preset: String = "flat",
    val bands: List<Float> = listOf(0f, 0f, 0f, 0f, 0f)
) {
    companion object {
        fun fromJson(obj: JSONObject?): EqStatus {
            if (obj == null) return EqStatus()
            val arr = obj.optJSONArray("bands")
            val list = List(5) { idx ->
                if (arr != null && idx < arr.length()) arr.optDouble(idx, 0.0).toFloat().coerceIn(-12f, 12f)
                else 0f
            }
            return EqStatus(
                enabled = obj.optBoolean("enabled", false),
                preset = obj.optString("preset", "flat"),
                bands = list
            )
        }
    }
}

data class NoiseSuppressionStatus(
    val active: Boolean,
    val mode: String,
    val averageMs: Double,
    val peakMs: Double,
    val deadlineMisses: Long,
    val hops: Long
)

data class VqeStatus(
    val erleDb: Float = 0f,
    val snrDb: Float = 0f,
    val lagMs: Int = 0,
    val bestMic: Int = 0,
    val bargeIn: Boolean = false,
    val refActive: Boolean = false,
    val sampleAgeMs: Long? = null,
    val noiseSuppression: NoiseSuppressionStatus? = null
) {
    companion object {
        fun fromJson(obj: JSONObject?): VqeStatus {
            if (obj == null) return VqeStatus()
            return VqeStatus(
                erleDb = obj.optDouble("erle_db", 0.0).toFloat(),
                snrDb = obj.optDouble("snr_db", 0.0).toFloat(),
                lagMs = obj.optInt("lag_ms", 0),
                bestMic = obj.optInt("best_mic", 0),
                bargeIn = obj.optBoolean("barge_in", false),
                refActive = obj.optBoolean("ref_active", false),
                sampleAgeMs = obj.optLong("sample_age_ms").takeIf { obj.has("sample_age_ms") },
                noiseSuppression = obj.optJSONObject("gtcrn")?.let { ns ->
                    NoiseSuppressionStatus(
                        active = ns.optBoolean("active"),
                        mode = ns.optString("mode"),
                        averageMs = ns.optDouble("infer_ms_avg", 0.0),
                        peakMs = ns.optDouble("infer_ms_max", 0.0),
                        deadlineMisses = ns.optLong("deadline_misses"),
                        hops = ns.optLong("hops")
                    )
                }
            )
        }
    }
}

enum class MusicQuality(val id: String, val label: String) {
    ECONOMY("economy", "Экономное"),
    BALANCED("balanced", "Оптимальное"),
    HIGH("high", "Высокое")
}

enum class WeatherOption(val key: String, val label: String, val subtitle: String = "") {
    WIND("wind", "Направление и скорость ветра"),
    HUMIDITY("humidity", "Влажность"),
    PRESSURE("pressure", "Атмосферное давление"),
    UV("uv", "УФ-индекс", "Максимальное значение за день"),
    WATER("water", "Температура моря", "При наличии данных вблизи города"),
    SUN("sun", "Восход и закат"),
    MOON("moon", "Фаза Луны", "Приблизительно"),
    FEELS_LIKE("feels_like", "Температура по ощущениям")
}

data class WeatherSettings(val city: String, val options: Set<WeatherOption>) {
    companion object {
        fun fromJson(json: JSONObject): WeatherSettings {
            val flags = json.optJSONObject("options")
            val options = WeatherOption.entries.filterTo(mutableSetOf()) { flags?.optBoolean(it.key) == true }
            return WeatherSettings(json.optString("city"), options)
        }
    }
}

data class SpeakerStatus(
    val model: String = "AtriOS Speaker",
    val codename: String = "",
    val rev: String = "",
    val soc: String = "",
    val arch: String = "",
    val os: String = "AtriOS",
    val fwVersion: String = "",
    val kernel: String = "",
    val localTime: String = "",
    val timezone: String = "UTC",
    val cpuTemp: Double = 0.0,
    val lux: Int? = null,
    val memUsedMb: Int = 0,
    val memTotalMb: Int = 0,
    val uptimeSec: Int = 0,
    val volume: Int = 60,
    val mute: Boolean = false,
    val speakersDesc: String = "",
    val micMuted: Boolean = false,
    val actionPressed: Boolean = false,
    val screenMode: String = "clock",
    val ringMode: String = "rainbow",
    val wifiConnected: Boolean = false,
    val wifiSsid: String = "",
    val wifiIp: String = "",
    val btSpeakerMode: Boolean = false,
    val btHidden: Boolean = false,
    val btAvailable: Boolean = false,
    val btDiscoverable: Boolean = false,
    val btPairRemainingSec: Int = 0,
    val pairedDevices: List<String> = emptyList(),
    val ai: AiStatus = AiStatus(),
    val musicQuality: MusicQuality? = null,
    val room: String? = null,
    val weather: WeatherSettings? = null,
    val vqe: VqeStatus = VqeStatus(),
    val eq: EqStatus = EqStatus(),
    val ota: OtaStatus = OtaStatus(),
    val ymusic: YMusicStatus = YMusicStatus(),
    val capabilities: DeviceCapabilities = DeviceCapabilities()
) {
    val bluetoothVisibility: String
        get() = when {
            !btAvailable -> "Bluetooth недоступен"
            !btDiscoverable -> "Скрыта из поиска"
            btPairRemainingSec > 0 -> "Видима ещё $btPairRemainingSec с"
            else -> "Видима в поиске"
        }
}
