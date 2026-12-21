package com.leftymods.atrios.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Equalizer
import androidx.compose.material.icons.rounded.RestartAlt
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.leftymods.atrios.model.EqStatus
import com.leftymods.atrios.ui.theme.AppPalette
import com.leftymods.atrios.ui.theme.TypeUI

private data class EqPresetDef(val id: String, val label: String, val bands: List<Float>)

private val EQ_PRESETS = listOf(
    EqPresetDef("flat", "Плоский", listOf(0f, 0f, 0f, 0f, 0f)),
    EqPresetDef("bass", "Бас+", listOf(6.5f, 3.5f, 0f, 1.0f, 2.0f)),
    EqPresetDef("vocal", "Вокал", listOf(-2.0f, 1.5f, 4.5f, 3.0f, 0.5f)),
    EqPresetDef("rock", "Рок", listOf(4.5f, 1.5f, -1.0f, 3.0f, 4.5f)),
    EqPresetDef("electronic", "Электро", listOf(5.5f, 2.0f, -0.5f, 2.5f, 5.0f)),
    EqPresetDef("night", "Ночной", listOf(-4.5f, -1.5f, 2.0f, 1.5f, -3.0f))
)

private val BAND_LABELS = listOf("60 Гц", "230 Гц", "910 Гц", "3.6 кГц", "14 кГц")

@Composable
fun EqualizerPanel(
    eq: EqStatus,
    palette: AppPalette,
    onApplyEq: (enabled: Boolean, preset: String, bands: List<Float>) -> Unit,
    onApplyTrims: (woofer: Int, tweeters: Int, headphone: Int, quietEnabled: Boolean, quietFloorDb: Int, quietBlendPct: Int) -> Unit = { _, _, _, _, _, _ -> }
) {
    var enabled by remember { mutableStateOf(eq.enabled) }
    var preset by remember { mutableStateOf(eq.preset) }
    var bands by remember { mutableStateOf(if (eq.bands.size == 5) eq.bands else listOf(0f, 0f, 0f, 0f, 0f)) }
    val lastLiveSent = remember { java.util.concurrent.atomic.AtomicLong(0L) }
    var wooferTrim by remember { mutableStateOf(0) }
    var tweetersTrim by remember { mutableStateOf(0) }
    var headphoneTrim by remember { mutableStateOf(0) }
    var quietEnabled by remember { mutableStateOf(false) }
    var quietFloorDb by remember { mutableStateOf(-24) }
    var quietBlendPct by remember { mutableStateOf(50) }

    LaunchedEffect(eq.enabled, eq.preset, eq.bands) {
        if (System.currentTimeMillis() - lastLiveSent.get() > 1500L) {
            enabled = eq.enabled
            preset = eq.preset
            if (eq.bands.size == 5) bands = eq.bands
        }
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(
                color = palette.surfaceBg,
                shape = RoundedCornerShape(topStart = TypeUI.RadiusSheet, topEnd = TypeUI.RadiusSheet)
            )
            .verticalScroll(rememberScrollState())
            .navigationBarsPadding()
            .padding(horizontal = 18.dp, vertical = 12.dp)
            .padding(bottom = 26.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp)
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            AtriIconBadge(
                icon = Icons.Rounded.Equalizer,
                tint = palette.accent,
                size = 42.dp,
                iconSize = 22.dp
            )
            AtriSectionTitle(
                text = "Эквалайзер колонки",
                subtitle = "5-полосный живой DSP (-12 .. +12 дБ)",
                modifier = Modifier.weight(1f)
            )
            AtriSwitch(
                checked = enabled,
                onCheckedChange = {
                    enabled = it
                    lastLiveSent.set(System.currentTimeMillis())
                    onApplyEq(enabled, preset, bands)
                },
                accentColor = palette.accent
            )
        }

        // Quick Presets Row
        LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            items(EQ_PRESETS, key = { it.id }) { p ->
                val active = preset == p.id && enabled
                Surface(
                    onClick = {
                        enabled = true
                        preset = p.id
                        bands = p.bands
                        lastLiveSent.set(System.currentTimeMillis())
                        onApplyEq(true, p.id, p.bands)
                    },
                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                    color = if (active) palette.accent else palette.cardBg,
                    border = BorderStroke(1.dp, if (active) palette.accent else TypeUI.Hairline)
                ) {
                    Text(
                        text = p.label,
                        color = if (active) palette.onAccent else TypeUI.TextPrimary,
                        fontWeight = FontWeight.SemiBold,
                        fontSize = 13.sp,
                        modifier = Modifier.padding(horizontal = 16.dp, vertical = 9.dp)
                    )
                }
            }
        }

        // 5 Full-Control Frequency Band Sliders
        AtriSurfaceCard(
            shape = RoundedCornerShape(TypeUI.RadiusCard),
            containerColor = palette.cardBg,
            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp)
        ) {
            Column(
                modifier = Modifier.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                BAND_LABELS.forEachIndexed { idx, label ->
                    val db = bands[idx]
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp)
                    ) {
                        Text(
                            text = label,
                            color = TypeUI.TextPrimary,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.Medium,
                            modifier = Modifier.width(54.dp)
                        )
                        Slider(
                            value = db,
                            onValueChange = { v ->
                                val rounded = kotlin.math.round(v * 2f) / 2f
                                val updated = bands.toMutableList().apply { this[idx] = rounded }
                                bands = updated
                                enabled = true
                                preset = "custom"
                                val now = System.currentTimeMillis()
                                if (now - lastLiveSent.get() >= 60L) {
                                    lastLiveSent.set(now)
                                    onApplyEq(true, "custom", updated)
                                }
                            },
                            onValueChangeFinished = {
                                lastLiveSent.set(System.currentTimeMillis())
                                onApplyEq(enabled, preset, bands)
                            },
                            valueRange = -12f..12f,
                            modifier = Modifier.weight(1f),
                            colors = SliderDefaults.colors(
                                thumbColor = if (enabled) palette.accent else TypeUI.TextSecondary,
                                activeTrackColor = if (enabled) palette.accent else TypeUI.TextSecondary.copy(alpha = 0.6f),
                                inactiveTrackColor = TypeUI.SwitchTrackOff
                            )
                        )
                        Text(
                            text = "%+.1f".format(db),
                            color = if (enabled && db != 0f) palette.accent else TypeUI.TextSecondary,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.width(42.dp)
                        )
                    }
                }
            }
        }

        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            Surface(
                onClick = {
                    val flat = listOf(0f, 0f, 0f, 0f, 0f)
                    bands = flat
                    preset = "flat"
                    lastLiveSent.set(System.currentTimeMillis())
                    onApplyEq(enabled, "flat", flat)
                },
                shape = RoundedCornerShape(TypeUI.RadiusPill),
                color = palette.accent.copy(alpha = 0.16f)
            ) {
                Row(
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 9.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    Icon(
                        imageVector = Icons.Rounded.RestartAlt,
                        contentDescription = null,
                        tint = palette.accent,
                        modifier = Modifier.size(16.dp)
                    )
                    Text(
                        text = "Сбросить в 0 дБ",
                        color = palette.accent,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                }
            }
        }

        // OpenStation Independent Amp Trims + Quiet Low End (night bass)
        HorizontalDivider(color = TypeUI.TextSecondary.copy(alpha = 0.14f))
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = "Триммеры усилителя (0.5 дБ/шаг)",
                    color = TypeUI.TextPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold
                )
                TextButton(
                    onClick = {
                        wooferTrim = 0
                        tweetersTrim = 0
                        headphoneTrim = 0
                        quietEnabled = false
                        quietFloorDb = -24
                        quietBlendPct = 50
                        onApplyTrims(0, 0, 0, false, -24, 50)
                    }
                ) {
                    Text("Сброс", color = palette.accent, fontSize = 12.sp)
                }
            }

            listOf(
                Triple("Вуфер", wooferTrim) { v: Int -> wooferTrim = v },
                Triple("Твитеры", tweetersTrim) { v: Int -> tweetersTrim = v },
                Triple("Наушники", headphoneTrim) { v: Int -> headphoneTrim = v }
            ).forEach { (label, value, setter) ->
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Text(label, color = TypeUI.TextSecondary, fontSize = 12.sp, modifier = Modifier.width(68.dp))
                    Slider(
                        value = value.toFloat(),
                        onValueChange = { setter(it.toInt()) },
                        onValueChangeFinished = {
                            onApplyTrims(wooferTrim, tweetersTrim, headphoneTrim, quietEnabled, quietFloorDb, quietBlendPct)
                        },
                        valueRange = -40f..40f,
                        modifier = Modifier.weight(1f),
                        colors = SliderDefaults.colors(
                            thumbColor = palette.accent,
                            activeTrackColor = palette.accent,
                            inactiveTrackColor = TypeUI.SwitchTrackOff
                        )
                    )
                    Text(
                        text = "%+.1f".format(value * 0.5f),
                        color = if (value != 0) palette.accent else TypeUI.TextSecondary,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.width(42.dp)
                    )
                }
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text("Quiet Low End (ночной бас)", color = TypeUI.TextPrimary, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                    Text("Плавное ослабление низов на тихой громкости", color = TypeUI.TextSecondary, fontSize = 11.sp)
                }
                Switch(
                    checked = quietEnabled,
                    onCheckedChange = {
                        quietEnabled = it
                        onApplyTrims(wooferTrim, tweetersTrim, headphoneTrim, it, quietFloorDb, quietBlendPct)
                    }
                )
            }

            if (quietEnabled) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Text("Глубина", color = TypeUI.TextSecondary, fontSize = 12.sp, modifier = Modifier.width(68.dp))
                    Slider(
                        value = quietFloorDb.toFloat(),
                        onValueChange = { quietFloorDb = it.toInt() },
                        onValueChangeFinished = {
                            onApplyTrims(wooferTrim, tweetersTrim, headphoneTrim, quietEnabled, quietFloorDb, quietBlendPct)
                        },
                        valueRange = -48f..-6f,
                        modifier = Modifier.weight(1f)
                    )
                    Text("${quietFloorDb} дБ", color = palette.accent, fontSize = 12.sp, modifier = Modifier.width(48.dp))
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Text("Граница", color = TypeUI.TextSecondary, fontSize = 12.sp, modifier = Modifier.width(68.dp))
                    Slider(
                        value = quietBlendPct.toFloat(),
                        onValueChange = { quietBlendPct = it.toInt() },
                        onValueChangeFinished = {
                            onApplyTrims(wooferTrim, tweetersTrim, headphoneTrim, quietEnabled, quietFloorDb, quietBlendPct)
                        },
                        valueRange = 15f..100f,
                        modifier = Modifier.weight(1f)
                    )
                    Text("${quietBlendPct}%", color = palette.accent, fontSize = 12.sp, modifier = Modifier.width(48.dp))
                }
            }
        }
    }
}
