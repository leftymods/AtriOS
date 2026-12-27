package com.leftymods.atrios.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.AutoAwesome
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.Psychology
import androidx.compose.material.icons.rounded.RestartAlt
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.leftymods.atrios.ui.theme.AppPalette
import com.leftymods.atrios.ui.theme.TypeUI

data class AtriSkill(
    val id: String,
    val title: String,
    val keywords: String,
    val prompt: String,
    val enabled: Boolean
)

data class SpeakerRelation(
    val id: String,
    val score: Int,
    val kindCount: Int,
    val rudeCount: Int
)

@Composable
fun SkillsAndRelationsSection(
    palette: AppPalette,
    modifier: Modifier = Modifier
) {
    var skillsExpanded by remember { mutableStateOf(false) }
    var voiceRelExpanded by remember { mutableStateOf(false) }

    var whisperReply by remember { mutableStateOf(true) }
    var expressiveVoice by remember { mutableStateOf(true) }
    var resetMessage by remember { mutableStateOf<String?>(null) }
    var showAddSkill by remember { mutableStateOf(false) }

    val skills = remember {
        mutableStateListOf(
            AtriSkill("storyteller", "Сказки", "сказка, расскажи историю", "Расскажи короткую, яркую, добрую сказку (3-5 предложений).", true),
            AtriSkill("characters", "Истории с персонажами", "персонаж, приключение, герой", "Придумай запоминающихся героев и короткую сценку с диалогом.", true),
            AtriSkill("bedtime", "Сказка на ночь", "на ночь, убаюкай, колыбельная", "Говори мягким шёпотом и расскажи короткую уютную сказку.", true)
        )
    }
    val relations = remember {
        mutableStateListOf(
            SpeakerRelation("speaker_1", 0, 0, 0),
            SpeakerRelation("speaker_2", 0, 0, 0)
        )
    }

    Column(modifier = modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        // 1. Skills submenu card (unified AtriSurfaceCard style, collapsed by default)
        AtriSurfaceCard(
            modifier = Modifier
                .fillMaxWidth()
                .clickable { skillsExpanded = !skillsExpanded },
            shape = RoundedCornerShape(TypeUI.RadiusCard),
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
                        icon = Icons.Rounded.AutoAwesome,
                        tint = palette.accent,
                        containerColor = palette.accent.copy(alpha = 0.14f),
                        size = 36.dp,
                        iconSize = 18.dp
                    )
                    Column(modifier = Modifier.weight(1f)) {
                        Text("Скиллы Атри", color = TypeUI.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                        Text("${skills.count { it.enabled }} из ${skills.size} активны", color = TypeUI.TextSecondary, fontSize = 12.sp)
                    }
                    Icon(
                        imageVector = if (skillsExpanded) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                        contentDescription = null,
                        tint = TypeUI.TextSecondary
                    )
                }

                AnimatedVisibility(visible = skillsExpanded) {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(top = 6.dp)) {
                        HorizontalDivider(color = TypeUI.Hairline)
                        skills.forEachIndexed { idx, sk ->
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.SpaceBetween
                            ) {
                                Column(modifier = Modifier.weight(1f).padding(end = 8.dp)) {
                                    Text(sk.title, color = TypeUI.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium)
                                    Text(sk.keywords, color = TypeUI.TextSecondary, fontSize = 11.sp)
                                }
                                Switch(
                                    checked = sk.enabled,
                                    onCheckedChange = { checked -> skills[idx] = sk.copy(enabled = checked) }
                                )
                            }
                        }
                        OutlinedButton(
                            onClick = { showAddSkill = true },
                            modifier = Modifier.fillMaxWidth(),
                            shape = RoundedCornerShape(TypeUI.RadiusPill)
                        ) {
                            Icon(Icons.Rounded.Add, contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(6.dp))
                            Text("Добавить скилл", fontSize = 13.sp)
                        }
                    }
                }
            }
        }

        // 2. Voice emotions, whisper reply, and speaker relationships (unified style, collapsed by default)
        AtriSurfaceCard(
            modifier = Modifier
                .fillMaxWidth()
                .clickable { voiceRelExpanded = !voiceRelExpanded },
            shape = RoundedCornerShape(TypeUI.RadiusCard),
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
                        icon = Icons.Rounded.Psychology,
                        tint = palette.accent,
                        containerColor = palette.accent.copy(alpha = 0.14f),
                        size = 36.dp,
                        iconSize = 18.dp
                    )
                    Column(modifier = Modifier.weight(1f)) {
                        Text("Эмоции и память голосов", color = TypeUI.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                        Text("Предпросмотр · не сохраняется на колонке", color = TypeUI.TextSecondary, fontSize = 12.sp)
                    }
                    Icon(
                        imageVector = if (voiceRelExpanded) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                        contentDescription = null,
                        tint = TypeUI.TextSecondary
                    )
                }

                AnimatedVisibility(visible = voiceRelExpanded) {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(top = 6.dp)) {
                        HorizontalDivider(color = TypeUI.Hairline)
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text("Отвечать шёпотом на шёпот", color = TypeUI.TextPrimary, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                                Text("Мягкий тихий голос ночью", color = TypeUI.TextSecondary, fontSize = 11.sp)
                            }
                            Switch(checked = whisperReply, onCheckedChange = { whisperReply = it })
                        }
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text("Эмоции в голосе", color = TypeUI.TextPrimary, fontSize = 13.sp, fontWeight = FontWeight.Medium)
                                Text("Интонации по контексту и отношению", color = TypeUI.TextSecondary, fontSize = 11.sp)
                            }
                            Switch(checked = expressiveVoice, onCheckedChange = { expressiveVoice = it })
                        }
                        OutlinedButton(
                            onClick = {
                                relations.replaceAll { it.copy(score = 0, kindCount = 0, rudeCount = 0) }
                                resetMessage = "Отношения сброшены"
                            },
                            modifier = Modifier.fillMaxWidth(),
                            shape = RoundedCornerShape(TypeUI.RadiusPill)
                        ) {
                            Icon(Icons.Rounded.RestartAlt, contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(6.dp))
                            Text("Сбросить память отношений", fontSize = 13.sp)
                        }
                        resetMessage?.let { msg ->
                            Text(msg, color = TypeUI.Success, fontSize = 12.sp)
                        }
                    }
                }
            }
        }
    }

    if (showAddSkill) {
        var title by remember { mutableStateOf("") }
        var keywords by remember { mutableStateOf("") }
        var prompt by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { showAddSkill = false },
            title = { Text("Новый скилл") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(value = title, onValueChange = { title = it }, label = { Text("Название") }, singleLine = true)
                    OutlinedTextField(value = keywords, onValueChange = { keywords = it }, label = { Text("Ключевые слова") }, singleLine = true)
                    OutlinedTextField(value = prompt, onValueChange = { prompt = it }, label = { Text("Инструкция") })
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        if (title.isNotBlank() && keywords.isNotBlank()) {
                            skills.add(AtriSkill("custom_${skills.size}", title.trim(), keywords.trim(), prompt.trim(), true))
                            showAddSkill = false
                        }
                    }
                ) { Text("Сохранить") }
            },
            dismissButton = {
                TextButton(onClick = { showAddSkill = false }) { Text("Отмена") }
            }
        )
    }
}
