package com.leftymods.atrios.ui

import android.content.Context
import android.database.ContentObserver
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.IntOffset

/** Follows Android's reduced-motion setting (system animation duration scale = 0). */
@Composable
fun rememberReducedMotion(): Boolean {
    val context = LocalContext.current
    var reducedMotion by remember { mutableStateOf(isReducedMotionEnabled(context)) }

    DisposableEffect(context) {
        val resolver = context.contentResolver
        val uri = Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE)
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) {
                reducedMotion = isReducedMotionEnabled(context)
            }
        }
        resolver.registerContentObserver(uri, false, observer)
        reducedMotion = isReducedMotionEnabled(context)
        onDispose { resolver.unregisterContentObserver(observer) }
    }

    return reducedMotion
}

/** Fade + vertical expansion used by diagnostic, OTA, and settings sections. */
fun atriExpandIn(reducedMotion: Boolean): EnterTransition =
    if (reducedMotion) {
        EnterTransition.None
    } else {
        fadeIn(tween(180, easing = FastOutSlowInEasing)) +
            expandVertically(
                animationSpec = spring(dampingRatio = 1f, stiffness = 360f),
                expandFrom = androidx.compose.ui.Alignment.Top
            )
    }

fun atriExpandOut(reducedMotion: Boolean): ExitTransition =
    if (reducedMotion) {
        ExitTransition.None
    } else {
        shrinkVertically(
            animationSpec = spring(dampingRatio = 1f, stiffness = 420f),
            shrinkTowards = androidx.compose.ui.Alignment.Top
        ) + fadeOut(tween(120))
    }

/** Consistent horizontal shared-axis transition used by app and nested screens. */
fun atriSharedAxisX(
    direction: Int,
    reducedMotion: Boolean,
    slideFraction: Float = 0.16f
): ContentTransform {
    if (reducedMotion) {
        return EnterTransition.None togetherWith ExitTransition.None
    }
    val dir = if (direction < 0) -1 else 1
    val slideSpec = spring<IntOffset>(dampingRatio = 1f, stiffness = 360f)
    val scaleSpec = tween<Float>(durationMillis = 240, easing = FastOutSlowInEasing)
    return (
        slideInHorizontally(animationSpec = slideSpec) { (it * slideFraction).toInt() * dir } +
            scaleIn(initialScale = 0.985f, animationSpec = scaleSpec) +
            fadeIn(animationSpec = tween(durationMillis = 200, easing = FastOutSlowInEasing))
        ).togetherWith(
            slideOutHorizontally(animationSpec = slideSpec) { -(it * slideFraction * 0.75f).toInt() * dir } +
                scaleOut(targetScale = 0.985f, animationSpec = tween(durationMillis = 170)) +
                fadeOut(animationSpec = tween(durationMillis = 150, easing = FastOutSlowInEasing))
        )
}

/** Subtle press-down feedback for cards and pills; disabled for reduced-motion. */
@Composable
fun Modifier.animatePressScale(
    interactionSource: MutableInteractionSource,
    pressedScale: Float = 0.98f
): Modifier {
    val reducedMotion = rememberReducedMotion()
    val pressed by interactionSource.collectIsPressedAsState()
    val scale by animateFloatAsState(
        targetValue = if (pressed && !reducedMotion) pressedScale else 1f,
        animationSpec = if (reducedMotion) snap() else spring(dampingRatio = 0.72f, stiffness = 520f),
        label = "pressScale"
    )
    return this.graphicsLayer {
        scaleX = scale
        scaleY = scale
    }
}

private fun isReducedMotionEnabled(context: Context): Boolean {
    val scale = try {
        Settings.Global.getFloat(
            context.contentResolver,
            Settings.Global.ANIMATOR_DURATION_SCALE,
            1f
        )
    } catch (_: Exception) {
        1f
    }
    return scale == 0f
}
