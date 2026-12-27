package com.leftymods.atrios.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Radio
import androidx.compose.material.icons.rounded.Stop
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.leftymods.atrios.model.YMusicStatus
import com.leftymods.atrios.ui.theme.AppPalette
import com.leftymods.atrios.ui.theme.TypeUI

data class RadioPresetUi(
    val id: String,
    val name: String,
    val genre: String,
    val url: String,
    val codec: String,
    val bitrate: Int
)

val BUILTIN_RADIO_PRESETS_UI = listOf(
    RadioPresetUi("ru_europa_plus", "Европа Плюс", "Поп", "http://ep256.hostingradio.ru:8052/europaplus256.mp3", "MP3", 256),
    RadioPresetUi("ru_rusradio", "Русское Радио", "Поп", "https://rusradio.hostingradio.ru/rusradio128.mp3", "MP3", 128),
    RadioPresetUi("ru_hit_fm", "Хит FM", "Поп", "https://hitfm.hostingradio.ru/hitfm128.mp3", "MP3", 128),
    RadioPresetUi("ru_marusya", "Маруся ФМ", "Поп", "https://listen.vdfm.ru:8000/marusya", "MP3", 128),
    RadioPresetUi("ru_vanya", "Радио Ваня", "Поп", "https://icecast-radiovanya.cdnvideo.ru/radiovanya", "AAC+", 64),
    RadioPresetUi("ru_record", "Radio Record", "Электроника", "https://radiorecord.hostingradio.ru/rr_main96.aacp", "AAC", 96),
    RadioPresetUi("ru_dfm_dance", "DFM Russian Dance", "Электроника", "https://dfm-dfmrusdance.hostingradio.ru/dfmrusdance96.aacp", "AAC+", 96),
    RadioPresetUi("ru_dfm_90", "DFM Дискач 90-х", "Ретро", "https://dfm-disc90.hostingradio.ru/disc9096.aacp", "AAC+", 96),
    RadioPresetUi("ru_mixadance", "Mixadance FM", "Электроника", "https://stream.mixadance.fm/mixadance", "MP3", 192),
    RadioPresetUi("ru_nashe", "Наше Радио", "Рок", "http://nashe1.hostingradio.ru/nashe-128.mp3", "MP3", 128),
    RadioPresetUi("ru_rus_rock", "Русский Рок", "Рок", "http://rock.volna.top/RusRock", "MP3", 128),
    RadioPresetUi("ru_monte_carlo", "Радио Монте-Карло", "Чилл", "https://mc-mcgold.hostingradio.ru/mcgold96.aacp", "AAC+", 96),
    RadioPresetUi("ru_relax_chill", "Relax FM Chillout", "Чилл", "https://pub0101.101.ru/stream/trust/mp3/128/24", "MP3", 128),
    RadioPresetUi("ru_relax_jazz", "Relax FM Smooth Jazz", "Джаз", "https://pub0201.101.ru/stream/trust/mp3/128/31", "MP3", 128),
    RadioPresetUi("ru_retro_fm", "Ретро ФМ", "Ретро", "http://retroserver.streamr.ru:8043/retro128", "MP3", 128),
    RadioPresetUi("ru_radio7", "Радио 7 на семи холмах", "Ретро", "http://radio7server.streamr.ru:8040/radio7256.mp3", "MP3", 256),
    RadioPresetUi("ru_chanson", "Шансон Радио", "Шансон", "http://chanson.hostingradio.ru:8041/chanson128.mp3", "MP3", 128),
    RadioPresetUi("ru_dorognoe", "Дорожное радио", "Шансон", "http://dorognoe.hostingradio.ru:8000/dorognoe", "MP3", 128),
    RadioPresetUi("ru_mayak", "Радио Маяк", "Новости", "http://icecast.vgtrk.cdnvideo.ru/mayakfm_mp3_192kbps", "MP3", 192),
    RadioPresetUi("ru_vesti_fm", "Вести FM", "Новости", "https://icecast-vgtrk.cdnvideo.ru/vestifm_mp3_192kbps", "MP3", 192),
    RadioPresetUi("ru_humor_fm", "Юмор FM (102 FM)", "Новости", "http://pub0101.101.ru:8000/stream/air/aac/64/102", "AAC", 64),
    RadioPresetUi("world_lofi", "Lofi 24/7", "Чилл", "http://usa9.fastcast4u.com/proxy/jamz?mp=/1", "MP3", 128),
    RadioPresetUi("world_paradise", "Radio Paradise", "Рок", "http://stream-uk1.radioparadise.com/mp3-192", "MP3", 192),
    RadioPresetUi("world_classic_vinyl", "Classic Vinyl HD", "Джаз", "https://icecast.walmradio.com:8443/classic", "MP3", 320),
)

@Composable
fun RadioSettingsSection(
    ymStatus: YMusicStatus,
    palette: AppPalette,
    onPlayRadio: (name: String, url: String) -> Unit,
    onStopRadio: () -> Unit,
    inSheet: Boolean = false,
    modifier: Modifier = Modifier
) {
    var expanded by remember(inSheet) { mutableStateOf(inSheet) }
    var selectedGenre by remember { mutableStateOf("Все") }
    var customUrl by remember { mutableStateOf("") }
    val genres = remember { listOf("Все") + BUILTIN_RADIO_PRESETS_UI.map { it.genre }.distinct() }
    val filtered = remember(selectedGenre) {
        if (selectedGenre == "Все") BUILTIN_RADIO_PRESETS_UI
        else BUILTIN_RADIO_PRESETS_UI.filter { it.genre == selectedGenre }
    }
    val isRadioPlaying = ymStatus.mode == "radio" && ymStatus.state == "playing"

    AtriSurfaceCard(
        modifier = modifier,
        shape = RoundedCornerShape(TypeUI.RadiusCard),
        containerColor = palette.cardBg,
        contentPadding = PaddingValues(14.dp)
    ) {
        Column {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(TypeUI.RadiusSm))
                    .clickable(enabled = !inSheet) { expanded = !expanded },
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                AtriIconBadge(
                    icon = Icons.Rounded.Radio,
                    tint = Color(0xFF4DA3FF),
                    containerColor = Color(0xFF4DA3FF).copy(alpha = 0.14f),
                    size = 36.dp,
                    iconSize = 18.dp
                )
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Интернет-радио",
                        color = TypeUI.TextPrimary,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = if (isRadioPlaying) {
                            "Играет: ${ymStatus.title.ifBlank { "радиопоток" }}"
                        } else {
                            "${BUILTIN_RADIO_PRESETS_UI.size} бесплатных станций + свой URL потока"
                        },
                        color = if (isRadioPlaying) TypeUI.Success else TypeUI.TextSecondary,
                        fontSize = 12.sp,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
                Surface(
                    shape = RoundedCornerShape(TypeUI.RadiusPill),
                    color = (if (isRadioPlaying) TypeUI.Success else Color(0xFF4DA3FF)).copy(alpha = 0.16f)
                ) {
                    Text(
                        text = if (isRadioPlaying) "В эфире" else "24 станции",
                        color = if (isRadioPlaying) TypeUI.Success else Color(0xFF4DA3FF),
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp)
                    )
                }
                Icon(
                    imageVector = if (expanded) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                    contentDescription = null,
                    tint = TypeUI.TextSecondary
                )
            }

            AnimatedVisibility(
                visible = expanded || inSheet,
                enter = expandVertically() + fadeIn(),
                exit = shrinkVertically() + fadeOut()
            ) {
                Column(modifier = Modifier.padding(top = 8.dp)) {
                    HorizontalDivider(color = TypeUI.Hairline, modifier = Modifier.padding(bottom = 10.dp))
                    if (isRadioPlaying) {
                        OutlinedButton(
                            onClick = onStopRadio,
                            modifier = Modifier.fillMaxWidth(),
                            shape = RoundedCornerShape(TypeUI.RadiusPill)
                        ) {
                            Icon(Icons.Rounded.Stop, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(6.dp))
                            Text("Остановить радио")
                        }
                        Spacer(Modifier.height(10.dp))
                    }

                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        genres.forEach { g ->
                            FilterChip(
                                selected = selectedGenre == g,
                                onClick = { selectedGenre = g },
                                label = { Text(g, fontSize = 12.sp) }
                            )
                        }
                    }

                    Spacer(Modifier.height(10.dp))

                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        filtered.forEach { st ->
                            val active = ymStatus.mode == "radio" &&
                                ymStatus.title.contains(st.name.substringBefore(" ("), ignoreCase = true)
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(TypeUI.RadiusSm))
                                    .background(
                                        if (active) Color(0xFF4DA3FF).copy(alpha = 0.14f)
                                        else TypeUI.SurfaceInteractive
                                    )
                                    .clickable { onPlayRadio(st.name, st.url) }
                                    .padding(horizontal = 12.dp, vertical = 10.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Box(
                                    modifier = Modifier
                                        .size(30.dp)
                                        .clip(CircleShape)
                                        .background(Color(0xFF4DA3FF).copy(alpha = if (active) 0.28f else 0.12f)),
                                    contentAlignment = Alignment.Center
                                ) {
                                    Icon(
                                        imageVector = if (active) Icons.Rounded.Stop else Icons.Rounded.PlayArrow,
                                        contentDescription = null,
                                        tint = Color(0xFF4DA3FF),
                                        modifier = Modifier.size(18.dp)
                                    )
                                }
                                Spacer(Modifier.width(10.dp))
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(
                                        text = st.name,
                                        color = TypeUI.TextPrimary,
                                        fontSize = 14.sp,
                                        fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                    Text(
                                        text = "${st.genre} • ${st.codec} ${st.bitrate} кбит/с",
                                        color = TypeUI.TextSecondary,
                                        fontSize = 12.sp
                                    )
                                }
                                if (active) {
                                    IconButton(onClick = onStopRadio, modifier = Modifier.size(32.dp)) {
                                        Icon(
                                            Icons.Rounded.Stop,
                                            contentDescription = "Стоп",
                                            tint = Color(0xFF4DA3FF),
                                            modifier = Modifier.size(18.dp)
                                        )
                                    }
                                }
                            }
                        }
                    }

                    Spacer(Modifier.height(14.dp))
                    Text(
                        text = "Своя радиостанция (URL)",
                        color = TypeUI.TextSecondary,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium
                    )
                    Spacer(Modifier.height(6.dp))
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp)
                    ) {
                        OutlinedTextField(
                            value = customUrl,
                            onValueChange = { customUrl = it },
                            placeholder = { Text("https://stream.example.com/radio.mp3", fontSize = 12.sp) },
                            singleLine = true,
                            modifier = Modifier.weight(1f)
                        )
                        Button(
                            onClick = {
                                val u = customUrl.trim()
                                if (u.startsWith("http://") || u.startsWith("https://")) {
                                    onPlayRadio("Своё радио", u)
                                }
                            },
                            enabled = customUrl.trim().startsWith("http://") || customUrl.trim().startsWith("https://"),
                            colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF4DA3FF)),
                            shape = RoundedCornerShape(TypeUI.RadiusPill)
                        ) {
                            Text("Вкл", color = Color.White)
                        }
                    }
                }
            }
        }
    }
}
