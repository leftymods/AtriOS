package com.leftymods.atrios

import android.annotation.SuppressLint
import android.bluetooth.BluetoothAdapter
import android.bluetooth.le.BluetoothLeScanner
import android.bluetooth.le.ScanCallback
import android.bluetooth.le.ScanFilter
import android.bluetooth.le.ScanResult
import android.bluetooth.le.ScanSettings
import android.os.Handler
import android.os.Looper

data class AtriNearbySpeaker(
    val mac: String,
    val modelName: String,
    val rssi: Int,
    val wifiConnected: Boolean,
    val hasPaired: Boolean,
    val lastSeenMs: Long
)

object AtriBleBeaconParser {
    const val COMPANY_ID: Int = 0xA7E1
    val MAGIC: ByteArray = byteArrayOf('A'.code.toByte(), 'T'.code.toByte(), 'R'.code.toByte(), 'I'.code.toByte())

    fun parseManufacturerData(data: ByteArray?, rssi: Int, nowMs: Long = System.currentTimeMillis()): AtriNearbySpeaker? {
        if (data == null || data.size < 13) return null
        if (data[0] != MAGIC[0] || data[1] != MAGIC[1] || data[2] != MAGIC[2] || data[3] != MAGIC[3]) {
            return null
        }
        val version = data[4].toInt() and 0xFF
        if (version != 1) return null
        val modelCode = data[5].toInt() and 0xFF
        val flags = data[6].toInt() and 0xFF
        val mac = String.format(
            "%02X:%02X:%02X:%02X:%02X:%02X",
            data[7].toInt() and 0xFF,
            data[8].toInt() and 0xFF,
            data[9].toInt() and 0xFF,
            data[10].toInt() and 0xFF,
            data[11].toInt() and 0xFF,
            data[12].toInt() and 0xFF
        )
        if (mac == "00:00:00:00:00:00") return null
        val modelName = when (modelCode) {
            0x53 -> "AtriStation Max"
            else -> "AtriStation"
        }
        return AtriNearbySpeaker(
            mac = mac,
            modelName = modelName,
            rssi = rssi,
            wifiConnected = (flags and 0x01) != 0,
            hasPaired = (flags and 0x02) != 0,
            lastSeenMs = nowMs
        )
    }
}

class AtriBleScanner(
    private val adapter: BluetoothAdapter?,
    private val onDevicesChanged: (List<AtriNearbySpeaker>) -> Unit,
    private val onScanError: (String) -> Unit = {}
) {
    private val mainHandler = Handler(Looper.getMainLooper())
    private val found = LinkedHashMap<String, AtriNearbySpeaker>()
    private var scanner: BluetoothLeScanner? = null
    private var activeCallback: ScanCallback? = null

    private val pruneRunnable = object : Runnable {
        override fun run() {
            if (activeCallback == null) return
            val cutoff = System.currentTimeMillis() - 12_000L
            val removed = found.entries.removeIf { it.value.lastSeenMs < cutoff }
            if (removed) emit()
            mainHandler.postDelayed(this, 3_000L)
        }
    }

    private fun emit() {
        val list = found.values.sortedByDescending { it.rssi }
        mainHandler.post { onDevicesChanged(list) }
    }

    @SuppressLint("MissingPermission")
    fun start(): Boolean {
        stop()
        if (adapter == null || !adapter.isEnabled) {
            onScanError("Включите Bluetooth на телефоне для поиска колонки")
            return false
        }
        val leScanner = adapter.bluetoothLeScanner
        if (leScanner == null) {
            onScanError("BLE-сканер недоступен на этом устройстве")
            return false
        }
        scanner = leScanner
        val cb = object : ScanCallback() {
            override fun onScanResult(callbackType: Int, result: ScanResult) {
                val mfg = result.scanRecord?.getManufacturerSpecificData(AtriBleBeaconParser.COMPANY_ID)
                val parsed = AtriBleBeaconParser.parseManufacturerData(mfg, result.rssi) ?: return
                found[parsed.mac] = parsed
                emit()
            }

            override fun onBatchScanResults(results: MutableList<ScanResult>) {
                var changed = false
                for (r in results) {
                    val mfg = r.scanRecord?.getManufacturerSpecificData(AtriBleBeaconParser.COMPANY_ID)
                    val parsed = AtriBleBeaconParser.parseManufacturerData(mfg, r.rssi) ?: continue
                    found[parsed.mac] = parsed
                    changed = true
                }
                if (changed) emit()
            }

            override fun onScanFailed(errorCode: Int) {
                mainHandler.post { onScanError("Не удалось запустить поиск BLE (код $errorCode)") }
            }
        }
        activeCallback = cb
        val filter = ScanFilter.Builder()
            .setManufacturerData(AtriBleBeaconParser.COMPANY_ID, AtriBleBeaconParser.MAGIC)
            .build()
        val settings = ScanSettings.Builder()
            .setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY)
            .build()
        return try {
            leScanner.startScan(listOf(filter), settings, cb)
            mainHandler.postDelayed(pruneRunnable, 3_000L)
            true
        } catch (e: SecurityException) {
            activeCallback = null
            onScanError("Нет разрешения на сканирование Bluetooth")
            false
        } catch (e: Throwable) {
            activeCallback = null
            onScanError("Ошибка запуска поиска: ${e.message ?: "неизвестно"}")
            false
        }
    }

    @SuppressLint("MissingPermission")
    fun stop() {
        mainHandler.removeCallbacks(pruneRunnable)
        val cb = activeCallback
        activeCallback = null
        if (cb != null) {
            runCatching { scanner?.stopScan(cb) }
        }
        found.clear()
    }
}
