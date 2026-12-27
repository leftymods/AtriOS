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


@SuppressLint("SetJavaScriptEnabled")
@Composable
internal fun YandexOAuthDialog(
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
internal fun YandexDeviceCodeDialog(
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
        containerColor = MaterialTheme.colorScheme.surface,
            shape = RoundedCornerShape(TypeUI.RadiusCard),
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
                    color = if (errorText != null) TypeUI.Destructive else TypeUI.TextSecondary,
                    fontSize = 14.sp
                )
                session?.let { s ->
                    Surface(
                        shape = RoundedCornerShape(TypeUI.RadiusSm),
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
                Text("Закрыть", color = TypeUI.TextSecondary)
            }
        }
    )
}
