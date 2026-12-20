package com.leftymods.atrios

import org.json.JSONObject
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder

/**
 * Yandex Music Device Code OAuth client (ya.ru/device).
 * Lets users sign in with a short code on any browser/phone without WebView or copying tokens.
 */
object YandexDeviceAuthClient {
    private const val DEVICE_CODE_URL = "https://oauth.yandex.ru/device/code"
    private const val TOKEN_URL = "https://oauth.yandex.ru/token"
    private const val CLIENT_ID = "23cabbbdc6cd418abb4b39c32c41195d"
    private const val CLIENT_SECRET = "53bc75238f0c4d08a118e51fe9203300"
    private const val SCOPE = "music:content music:read music:write"

    data class Session(
        val deviceCode: String,
        val userCode: String,
        val verificationUrl: String,
        val intervalSecs: Long,
        val expiresInSecs: Long,
    )

    sealed class PollResult {
        data object Pending : PollResult()
        data object SlowDown : PollResult()
        data class Expired(val message: String) : PollResult()
        data class Error(val message: String) : PollResult()
        data class Authorized(val accessToken: String) : PollResult()
    }

    fun requestDeviceCode(): Result<Session> {
        return try {
            val body = "client_id=" + URLEncoder.encode(CLIENT_ID, "UTF-8") +
                "&scope=" + URLEncoder.encode(SCOPE, "UTF-8")
            val (code, raw) = postForm(DEVICE_CODE_URL, body, connectMs = 10_000, readMs = 12_000)
            if (code !in 200..299) {
                return Result.failure(IOException("HTTP $code"))
            }
            val j = JSONObject(raw)
            val deviceCode = j.optString("device_code").trim()
            val userCode = j.optString("user_code").trim()
            if (deviceCode.isEmpty() || userCode.isEmpty()) {
                return Result.failure(IOException("Некорректный ответ Yandex OAuth"))
            }
            val url = j.optString("verification_url").trim().ifEmpty { "https://ya.ru/device" }
            val interval = j.optLong("interval", 5L).coerceAtLeast(2L)
            val expires = j.optLong("expires_in", 300L).coerceAtLeast(30L)
            Result.success(Session(deviceCode, userCode, url, interval, expires))
        } catch (t: Throwable) {
            Result.failure(t)
        }
    }

    fun pollToken(deviceCode: String): PollResult {
        return try {
            val body = "grant_type=device_code" +
                "&code=" + URLEncoder.encode(deviceCode, "UTF-8") +
                "&client_id=" + URLEncoder.encode(CLIENT_ID, "UTF-8") +
                "&client_secret=" + URLEncoder.encode(CLIENT_SECRET, "UTF-8")
            val (code, raw) = postForm(TOKEN_URL, body, connectMs = 8_000, readMs = 10_000)
            val j = try {
                JSONObject(raw)
            } catch (_: Throwable) {
                JSONObject()
            }
            if (code in 200..299) {
                val tok = j.optString("access_token").trim()
                if (tok.isNotEmpty()) return PollResult.Authorized(tok)
            }
            when (j.optString("error")) {
                "authorization_pending" -> PollResult.Pending
                "slow_down" -> PollResult.SlowDown
                "expired_token" -> PollResult.Expired(j.optString("error_description").ifEmpty { "Код истёк" })
                else -> PollResult.Error(j.optString("error_description").ifEmpty { "HTTP $code" })
            }
        } catch (t: Throwable) {
            PollResult.Error(t.message ?: "Ошибка сети")
        }
    }

    private fun postForm(url: String, body: String, connectMs: Int, readMs: Int): Pair<Int, String> {
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            requestMethod = "POST"
            connectTimeout = connectMs
            readTimeout = readMs
            doOutput = true
            setRequestProperty("Content-Type", "application/x-www-form-urlencoded; charset=UTF-8")
            setRequestProperty("Accept", "application/json")
        }
        return try {
            conn.outputStream.use { it.write(body.toByteArray(Charsets.UTF_8)) }
            val code = conn.responseCode
            val stream = if (code < 400) conn.inputStream else conn.errorStream
            val raw = stream?.bufferedReader(Charsets.UTF_8)?.use { it.readText() } ?: ""
            code to raw
        } finally {
            conn.disconnect()
        }
    }
}
