package com.leftymods.atrios.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.AutoAwesome
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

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

    // 1. Skills submenu card
    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(18.dp))
            .background(Color(0xFF1A1D24))
            .padding(16.dp)
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clickable { skillsExpanded = !skillsExpanded },
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Default.AutoAwesome, contentDescription = null, tint = Color(0xFF7A5AF8), modifier = Modifier.size(20.dp))
                Spacer(Modifier.width(10.dp))
                Text("Скиллы Атри", color = Color.White, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
            }
            Icon(
                if (skillsExpanded) Icons.Default.ExpandLess else Icons.Default.ExpandMore,
                contentDescription = null,
                tint = Color(0xFF9AA0AC)
            )
        }
        AnimatedVisibility(visible = skillsExpanded) {
            Column(modifier = Modifier.padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "Навыки (сказки, истории с персонажами, свои сценарии) активируются по ключевым словам.",
                    color = Color(0xFF9AA0AC),
                    fontSize = 12.sp
                )
                skills.forEachIndexed { idx, sk ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .background(Color(0xFF232732))
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween
                    ) {
                        Column(modifier = Modifier.weight(1f).padding(end = 8.dp)) {
                            Text(sk.title, color = Color.White, fontSize = 14.sp, fontWeight = FontWeight.Medium)
                            Text(sk.keywords, color = Color(0xFF9AA0AC), fontSize = 11.sp)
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
                    shape = RoundedCornerShape(12.dp)
                ) {
                    Icon(Icons.Default.Add, contentDescription = null, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Добавить скилл", fontSize = 13.sp)
                }
            }
        }
    }

    Spacer(Modifier.height(12.dp))

    // 2. Voice emotions, whisper reply, and speaker relationship database card
    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(18.dp))
            .background(Color(0xFF1A1D24))
            .padding(16.dp)
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clickable { voiceRelExpanded = !voiceRelExpanded },
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween
        ) {
            Text("Эмоции, шёпот и отношения", color = Color.White, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
            Icon(
                if (voiceRelExpanded) Icons.Default.ExpandLess else Icons.Default.ExpandMore,
                contentDescription = null,
                tint = Color(0xFF9AA0AC)
            )
        }
        AnimatedVisibility(visible = voiceRelExpanded) {
            Column(modifier = Modifier.padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Text("Отвечать шёпотом на шёпот", color = Color.White, fontSize = 14.sp)
                    Switch(checked = whisperReply, onCheckedChange = { whisperReply = it })
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Text("Эмоциональный голос", color = Color.White, fontSize = 14.sp)
                    Switch(checked = expressiveVoice, onCheckedChange = { expressiveVoice = it })
                }
                HorizontalDivider(color = Color(0xFF2B303C))
                Text("Профили собеседников (по голосу)", color = Color(0xFF9AA0AC), fontSize = 12.sp)
                relations.forEach { rel ->
                    val moodLabel = when {
                        rel.score <= -50 -> "Сильно обижена"
                        rel.score <= -15 -> "Обижена"
                        rel.score >= 25 -> "Дружелюбна"
                        else -> "Нейтральна"
                    }
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(10.dp))
                            .background(Color(0xFF232732))
                            .padding(horizontal = 12.dp, vertical = 8.dp),
                        horizontalArrangement = Arrangement.SpaceBetween
                    ) {
                        Text("${rel.id} • $moodLabel", color = Color.White, fontSize = 13.sp)
                        Text("${rel.score}", color = Color(0xFF7A5AF8), fontSize = 13.sp, fontWeight = FontWeight.Bold)
                    }
                }
                Button(
                    onClick = {
                        for (i in relations.indices) {
                            relations[i] = relations[i].copy(score = 0, kindCount = 0, rudeCount = 0)
                        }
                        resetMessage = "Отношения сброшены — Атри забыла прошлые обиды."
                    },
                    modifier = Modifier.fillMaxWidth(),
                    colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF4A252B)),
                    shape = RoundedCornerShape(12.dp)
                ) {
                    Icon(Icons.Default.Refresh, contentDescription = null, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Сбросить отношения / забыть пользователей", color = Color.White, fontSize = 13.sp)
                }
                resetMessage?.let {
                    Text(it, color = Color(0xFF6CE9A6), fontSize = 12.sp)
                }
            }
        }
    }

    if (showAddSkill) {
        var title by remember { mutableStateOf("") }
        var kws by remember { mutableStateOf("") }
        var prompt by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = { showAddSkill = false },
            title = { Text("Новый скилл") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(value = title, onValueChange = { title = it }, label = { Text("Название") }, singleLine = true)
                    OutlinedTextField(value = kws, onValueChange = { kws = it }, label = { Text("Ключевые слова через запятую") }, singleLine = true)
                    OutlinedTextField(value = prompt, onValueChange = { prompt = it }, label = { Text("Инструкция для Атри") })
                }
            },
            confirmButton = {
                TextButton(onClick = {
                    if (title.isNotBlank() && prompt.isNotBlank()) {
                        skills.add(
                            AtriSkill(
                                id = "custom_${skills.size + 1}",
                                title = title.trim(),
                                keywords = kws.trim().ifBlank { title.trim().lowercase() },
                                prompt = prompt.trim(),
                                enabled = true
                            )
                        )
                        showAddSkill = false
                    }
                }) { Text("Добавить") }
            },
            dismissButton = {
                TextButton(onClick = { showAddSkill = false }) { Text("Отмена") }
            }
        )
    }
}
