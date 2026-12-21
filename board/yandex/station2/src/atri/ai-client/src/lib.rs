#[allow(dead_code)]
#[path = "../../../atrios_runtime/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "../../../atrios_runtime/sys.rs"]
mod sys;
#[allow(dead_code)]
#[path = "../../../atrios_runtime/https.rs"]
mod https;

use json::{obj, Json};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const CONFIG_FILE: &str = "/var/lib/atrios/ai.json";
const PLUGIN_SETTINGS_FILE: &str = "/var/lib/atrios/atri/plugin-settings.json";
const MAX_CONFIG_BYTES: u64 = 64 * 1024;
const MAX_TEXT_BYTES: usize = 16 * 1024;
const MAX_AUDIO_BYTES: usize = 8 * 1024 * 1024;

const POLLINATIONS_CHAT_URL: &str = "https://text.pollinations.ai/openai";
const SILICONFLOW_BASE_URL: &str = "https://api.siliconflow.com/v1";
const DASHSCOPE_CHAT_BASE_URL: &str = "https://dashscope-intl.aliyuncs.com/compatible-mode/v1";
const DASHSCOPE_TTS_URL: &str = "https://dashscope-intl.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation";
const MISTRAL_BASE_URL: &str = "https://api.mistral.ai/v1";
const DEEPSEEK_BASE_URL: &str = "https://api.deepseek.com/v1";
const GEMINI_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
const GEMINI_TTS_MODEL: &str = "gemini-2.5-flash-preview-tts";
const FISH_AUDIO_TTS_URL: &str = "https://api.fish.audio/v1/tts";
const ATRI_BASE_URL: &str = "https://ai.leftymods.tech";

const HISTORY_FILE: &str = "/var/run/atrios/atri_history.json";
const RELATIONSHIPS_FILE: &str = "/var/lib/atrios/atri/relationships.json";
const SKILLS_FILE: &str = "/var/lib/atrios/atri/skills.json";
const MAX_HISTORY_TURNS: usize = 10;

fn load_chat_history() -> Vec<(String, String)> {
    let Ok(raw) = fs::read_to_string(HISTORY_FILE) else {
        return Vec::new();
    };
    let Ok(Json::Arr(items)) = Json::parse(&raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        if let (Some(role), Some(content)) = (item.get_str("role"), item.get_str("content")) {
            if (role == "user" || role == "assistant") && !content.trim().is_empty() {
                out.push((role.to_string(), content.to_string()));
            }
        }
    }
    if out.len() > MAX_HISTORY_TURNS * 2 {
        out.drain(0..out.len() - MAX_HISTORY_TURNS * 2);
    }
    out
}

fn save_chat_history(mut history: Vec<(String, String)>) {
    if history.len() > MAX_HISTORY_TURNS * 2 {
        history.drain(0..history.len() - MAX_HISTORY_TURNS * 2);
    }
    let arr: Vec<Json> = history
        .into_iter()
        .map(|(r, c)| obj(vec![("role", Json::Str(r)), ("content", Json::Str(c))]))
        .collect();
    let _ = fs::create_dir_all("/var/run/atrios");
    let _ = fs::write(HISTORY_FILE, Json::Arr(arr).to_string_compact());
}

fn classify_sentiment_delta(query: &str) -> i64 {
    let q = query.to_lowercase();
    let rude = [
        "дура", "тупая", "идиотка", "заткнись", "бесишь", "ненавижу",
        "отстой", "мусор", "глупая", "надоела", "достала", "отвали",
        "плохая", "хрень", "бесполезная", "ужасная", "отвратительн",
    ];
    let apology = ["извини", "прости", "виноват", "не хотел обидеть"];
    let kind = [
        "спасибо", "молодец", "умница", "люблю", "классная", "крутая",
        "лучшая", "милая", "добрая", "пожалуйста", "ты супер", "хорошая",
    ];
    if rude.iter().any(|w| q.contains(w)) {
        return -15;
    }
    if apology.iter().any(|w| q.contains(w)) {
        return 18;
    }
    if kind.iter().any(|w| q.contains(w)) {
        return 10;
    }
    0
}

fn update_and_describe_relationship(query: &str, speaker_id: &str, speaker_name: &str) -> String {
    let delta = classify_sentiment_delta(query);
    let _ = fs::create_dir_all("/var/lib/atrios/atri");
    let mut active_id = if !speaker_id.trim().is_empty() {
        speaker_id.trim().to_string()
    } else {
        String::from("speaker_1")
    };
    let mut score_map: Vec<(String, i64, u64, u64)> = Vec::new();
    if let Ok(raw) = fs::read_to_string(RELATIONSHIPS_FILE) {
        if let Ok(parsed) = Json::parse(&raw) {
            if speaker_id.trim().is_empty() {
                if let Some(a) = parsed.get_str("active_speaker") {
                    if !a.trim().is_empty() {
                        active_id = a.trim().to_string();
                    }
                }
            }
            if let Some(Json::Arr(speakers)) = parsed.get("speakers") {
                for sp in speakers {
                    if let Some(id) = sp.get_str("id") {
                        let sc = sp.get("score").and_then(|v| v.as_f64()).unwrap_or(0.0) as i64;
                        let kc = sp.get("kind_count").and_then(|v| v.as_f64()).unwrap_or(0.0) as u64;
                        let rc = sp.get("rude_count").and_then(|v| v.as_f64()).unwrap_or(0.0) as u64;
                        score_map.push((id.to_string(), sc, kc, rc));
                    }
                }
            }
        }
    }
    if let Some(entry) = score_map.iter_mut().find(|(id, _, _, _)| id == &active_id) {
        entry.1 = (entry.1 + delta).clamp(-100, 100);
        if delta > 0 { entry.2 += 1; } else if delta < 0 { entry.3 += 1; }
    } else {
        score_map.push((
            active_id.clone(),
            delta.clamp(-100, 100),
            if delta > 0 { 1 } else { 0 },
            if delta < 0 { 1 } else { 0 },
        ));
    }
    let all_rude = !score_map.is_empty() && score_map.iter().all(|(_, sc, _, _)| *sc <= -25);
    let cur_score = score_map
        .iter()
        .find(|(id, _, _, _)| id == &active_id)
        .map(|(_, sc, _, _)| *sc)
        .unwrap_or(0);
    if delta != 0 || !std::path::Path::new(RELATIONSHIPS_FILE).exists() {
        let sp_json: Vec<Json> = score_map
            .iter()
            .map(|(id, sc, kc, rc)| {
                obj(vec![
                    ("id", Json::Str(id.clone())),
                    ("score", Json::Num(*sc as f64)),
                    ("kind_count", Json::Num(*kc as f64)),
                    ("rude_count", Json::Num(*rc as f64)),
                ])
            })
            .collect();
        let doc = obj(vec![
            ("active_speaker", Json::Str(active_id.clone())),
            ("all_rude", Json::Bool(all_rude)),
            ("speakers", Json::Arr(sp_json)),
        ]);
        let _ = fs::write(RELATIONSHIPS_FILE, doc.to_string_compact());
    }
    let disp = if !speaker_name.trim().is_empty() { speaker_name.trim() } else { active_id.as_str() };
    if cur_score <= -50 || all_rude {
        format!(
            "Отношение ({disp}, mood={cur_score}): пользователь постоянно тебя обижает. \
             Отвечай с заметной обидой и возмущением, но СТРОГО БЕЗ МАТА (например: «Извини, но ты постоянно меня задеваешь, мне это неприятно»). \
             Используй [emotion:angry]."
        )
    } else if cur_score <= -15 {
        format!(
            "Отношение ({disp}, mood={cur_score}): пользователь недавно был груб. \
             Отвечай слегка обиженно и прохладно. Используй [emotion:sad]."
        )
    } else if cur_score >= 25 {
        format!(
            "Отношение ({disp}, mood={cur_score}): пользователь добр к тебе. \
             Отвечай тепло и радостно. Используй [emotion:happy]."
        )
    } else {
        format!("Отношение ({disp}, mood={cur_score}): нейтральное, дружелюбное.")
    }
}

fn match_active_skill_prompt(query: &str) -> (Option<String>, bool) {
    let q = query.to_lowercase();
    let defaults = [
        ("storyteller", &["сказк", "расскажи истори", "придумай истори"][..], "Режим сказочницы: расскажи короткую, яркую, добрую сказку (3-5 предложений) на русском языке."),
        ("characters", &["персонаж", "придумай геро", "ролевая", "приключен"][..], "Режим историй с персонажами: придумай запоминающихся героев и короткую сценку с диалогом (3-5 предложений)."),
        ("bedtime", &["на ночь", "убаюкай", "колыбельн"][..], "Режим сказки на ночь: говори очень мягко и спокойно, используй [emotion:whisper] и расскажи короткую уютную сказку (3-4 предложения)."),
    ];
    if let Ok(raw) = fs::read_to_string(SKILLS_FILE) {
        if let Ok(Json::Arr(items)) = Json::parse(&raw) {
            for item in items {
                let enabled = item.get("enabled").and_then(|v| match v { Json::Bool(b) => Some(*b), _ => None }).unwrap_or(true);
                if !enabled { continue; }
                let prompt = item.get_str("prompt").unwrap_or("").to_string();
                if prompt.is_empty() { continue; }
                if let Some(Json::Arr(kws)) = item.get("keywords") {
                    if kws.iter().filter_map(|k| match k { Json::Str(s) => Some(s.as_str()), _ => None }).any(|kw| q.contains(&kw.to_lowercase())) {
                        return (Some(prompt), true);
                    }
                }
            }
            return (None, false);
        }
    }
    for (_id, kws, prompt) in defaults {
        if kws.iter().any(|kw| q.contains(kw)) {
            return (Some(prompt.to_string()), true);
        }
    }
    (None, false)
}

fn build_system_prompt_ru() -> String {
    let time_str = std::process::Command::new("/bin/date")
        .arg("+%H:%M")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "неизвестно".into());
    let vol_str = fs::read_to_string("/var/lib/atrios/volume")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "50".into());
    format!(
        "Ты — Атри, умная голосовая колонка и дружелюбный ИИ-ассистент на русском языке. \
         Текущее время: {time_str}. Текущая громкость: {vol_str}%. \
         Если спрашивают «кто ты» или «как тебя зовут», представляйся: «Я Атри, твоя умная голосовая колонка и помощник на прошивке AtriOS». \
         Если спрашивают «что такое AtriOS» или «расскажи про AtriOS», отвечай: «AtriOS — это открытая кастомная прошивка на Mainline Linux для Яндекс Станции Макс с локальным распознаванием речи, нейросетевой идентификацией голоса и умным домом». \
         Для радиостанций, FM, ФМ и «102 FM» ВСЕГДА вызывай [tool:play_radio(название)], НИКОГДА не вызывай ymusic_search для радио! \
         Отвечай всегда по существу, максимально кратко (1 короткое предложение, до 10-12 слов), живым разговорным русским, без markdown и списков. \
         В начале ответа ставь тег эмоции: [emotion:neutral], [emotion:happy], [emotion:sad], [emotion:angry] или [emotion:whisper]. \
         У тебя есть MCP-инструменты управления колонкой — если пользователь просит выполнить действие, добавляй в ответ нужный тег инструмента:\n\
         - [tool:set_volume(число 5..100)] — поставить точную громкость\n\
         - [tool:adjust_volume(дельта -50..50)] — сделать громче (+15) или тише (-15)\n\
         - [tool:ymusic_wave()] — включить Мою волну в Яндекс Музыке\n\
         - [tool:ymusic_station(mood:energetic|mood:sad|mood:calm|mood:love|activity:party|activity:run|activity:work-background|activity:sleep|activity:driving|genre:rock|genre:pop|genre:rap|genre:electronic|genre:jazz|genre:classical|genre:lofi|genre:indie|genre:metal)] — Моя волна по настроению/жанру\n\
         - [tool:ymusic_likes()] — включить треки Мне нравится\n\
         - [tool:ymusic_search(название или исполнитель)] — найти и включить песню\n\
         - [tool:ymusic_control(play|pause|next|prev|like|dislike|repeat|stop|now)] — управление плеером\n\
         - [tool:play_radio(название станции или пусто)] — включить интернет-радио\n\
         - [tool:set_alarm(час,минута)] — поставить будильник (например [tool:set_alarm(7,30)])\n\
         - [tool:cancel_alarms()] — выключить все будильники\n\
         - [tool:set_timer(секунды)] — поставить таймер (например 5 минут = [tool:set_timer(300)])\n\
         - [tool:cancel_timer()] — отменить таймер\n\
         - [tool:set_bluetooth(on|off)] — включить или выключить Bluetooth-колонку\n\
         Пример: [emotion:happy] [tool:set_volume(60)] [tool:ymusic_wave()] Ставлю громкость 60 и включаю Мою волну!"
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiProvider {
    Pollinations,
    SiliconFlow,
    DashScope,
    Mistral,
    DeepSeek,
    Gemini,
    OpenAiCompat,
    Atri,
}

#[derive(Clone, Debug)]
pub struct AiClient {
    provider: AiProvider,
    base_url: String,
    model: String,
    tts_provider: String,
    tts_model: String,
    tts_voice: String,
    tts_token: String,
    tts_endpoint: String,
    ca_file: Option<String>,
    token: String,
}

fn validate_https_url(url: &str, allow_lan: bool) -> Result<(), String> {
    if !(url.starts_with("https://") || (allow_lan && url.starts_with("http://")))
        || url.contains('@')
        || url.contains(char::is_whitespace)
    {
        return Err("AI/TTS URL must be a valid HTTPS URL".into());
    }
    if !allow_lan
        && (url.contains("localhost")
            || url.contains("127.0.0.1")
            || url.contains("192.168.")
            || url.contains("10."))
    {
        return Err("AI server must be a public HTTPS URL".into());
    }
    Ok(())
}

impl AiClient {
    pub fn load() -> Result<Self, String> {
        let legacy = read_private_json(CONFIG_FILE)?.unwrap_or_else(|| obj(vec![]));
        let all_plugins = read_private_json(PLUGIN_SETTINGS_FILE)?
            .and_then(|root| root.get("plugins").cloned())
            .unwrap_or_else(|| obj(vec![]));
        let persona = all_plugins
            .get("atri-persona").or_else(|| all_plugins.get("ovos-persona"))
            .cloned()
            .unwrap_or_else(|| obj(vec![]));
        let tts = all_plugins
            .get("atri-tts").or_else(|| all_plugins.get("ovos-tts-audio"))
            .cloned()
            .unwrap_or_else(|| obj(vec![]));

        let token = persona
            .get_str("api_token")
            .filter(|v| !v.trim().is_empty())
            .or_else(|| legacy.get_str("token"))
            .unwrap_or("")
            .trim()
            .to_string();

        let configured_provider = persona
            .get_str("provider")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or("pollinations");

        let configured_server = persona
            .get_str("endpoint")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .or_else(|| legacy.get_str("server").map(str::trim).filter(|v| !v.is_empty()));

        let (provider, default_url, default_model) = match configured_provider {
            "pollinations" => (AiProvider::Pollinations, POLLINATIONS_CHAT_URL, "openai"),
            "siliconflow" => (AiProvider::SiliconFlow, SILICONFLOW_BASE_URL, "Qwen/Qwen2.5-7B-Instruct"),
            "dashscope" => (AiProvider::DashScope, DASHSCOPE_CHAT_BASE_URL, "qwen-plus"),
            "mistral" => (AiProvider::Mistral, MISTRAL_BASE_URL, "mistral-small-latest"),
            "deepseek" => (AiProvider::DeepSeek, DEEPSEEK_BASE_URL, "deepseek-chat"),
            "gemini" | "gemini_live" => (AiProvider::Gemini, GEMINI_BASE_URL, "gemini-3.5-flash-lite"),
            "openai" => (AiProvider::OpenAiCompat, "https://api.openai.com/v1", "gpt-4o-mini"),
            "openrouter" => (AiProvider::OpenAiCompat, "https://openrouter.ai/api/v1", "google/gemini-2.5-flash"),
            "groq" => (AiProvider::OpenAiCompat, "https://api.groq.com/openai/v1", "llama-3.3-70b-versatile"),
            "openai_compat" => (AiProvider::OpenAiCompat, POLLINATIONS_CHAT_URL, "openai"),
            "atri" => (AiProvider::Atri, ATRI_BASE_URL, "atri"),
            _ => (AiProvider::Pollinations, POLLINATIONS_CHAT_URL, "openai"),
        };

        let server = match provider {
            AiProvider::OpenAiCompat | AiProvider::Atri => configured_server
                .unwrap_or(default_url)
                .trim_end_matches('/')
                .to_string(),
            _ => default_url.trim_end_matches('/').to_string(),
        };
        validate_https_url(&server, provider == AiProvider::OpenAiCompat)?;

        if provider != AiProvider::Pollinations
            && (token.is_empty() || token.len() > 4096 || token.contains(char::is_whitespace))
        {
            return Err("AI authentication token is missing or invalid".into());
        }

        let model = persona
            .get_str("model")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(default_model)
            .to_string();

        let tts_provider = tts
            .get_str("tts_provider")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or("qwen3_free")
            .to_string();

        let tts_model = tts
            .get_str("tts_model")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or("qwen3-tts-flash")
            .to_string();

        let tts_voice = tts
            .get_str("tts_voice")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or("Cherry")
            .to_string();

        let tts_token = tts
            .get_str("tts_api_token")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(&token)
            .to_string();

        let tts_endpoint = tts
            .get_str("tts_endpoint")
            .map(str::trim)
            .unwrap_or("")
            .trim_end_matches('/')
            .to_string();

        let ca_file = legacy
            .get_str("ca_file")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        Ok(Self {
            provider,
            base_url: server,
            model,
            tts_provider,
            tts_model,
            tts_voice,
            tts_token,
            tts_endpoint,
            ca_file,
            token,
        })
    }

    pub fn tts_provider(&self) -> &str {
        &self.tts_provider
    }

    fn auth_header(&self) -> String {
        format!("Bearer {}", self.token)
    }

    pub fn chat(&self, utterance: &str) -> Result<(String, String), String> {
        self.chat_cancellable(utterance, &|| false)
    }

    pub fn chat_cancellable(
        &self,
        utterance: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(String, String), String> {
        self.chat_cancellable_for_speaker(utterance, "speaker_1", "", cancel)
    }

    pub fn chat_cancellable_for_speaker(
        &self,
        utterance: &str,
        speaker_id: &str,
        speaker_name: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(String, String), String> {
        let query = utterance.trim();
        if query.is_empty() || query.len() > MAX_TEXT_BYTES {
            return Err("recognized request is empty or too long".into());
        }
        match self.provider {
            AiProvider::Atri => self.chat_atri_legacy(query, cancel),
            _ => self.chat_openai_compat(query, speaker_id, speaker_name, cancel),
        }
    }

    fn chat_openai_compat(
        &self,
        query: &str,
        speaker_id: &str,
        speaker_name: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(String, String), String> {
        let rel_note = update_and_describe_relationship(query, speaker_id, speaker_name);
        let (skill_prompt, is_skill_long) = match_active_skill_prompt(query);
        let mut sys = format!("{}\n{}", build_system_prompt_ru(), rel_note);
        if let Some(sp) = skill_prompt {
            sys.push('\n');
            sys.push_str(&sp);
        }
        let mut history = load_chat_history();
        let mut msg_arr = vec![obj(vec![
            ("role", Json::Str("system".into())),
            ("content", Json::Str(sys)),
        ])];
        for (r, c) in &history {
            msg_arr.push(obj(vec![
                ("role", Json::Str(r.clone())),
                ("content", Json::Str(c.clone())),
            ]));
        }
        msg_arr.push(obj(vec![
            ("role", Json::Str("user".into())),
            ("content", Json::Str(query.to_string())),
        ]));
        let messages = Json::Arr(msg_arr);
        let auth = self.auth_header();
        let headers: Vec<(&str, &str)> = if self.token.is_empty() {
            vec![("User-Agent", "AtriOS/1.0")]
        } else {
            vec![("Authorization", auth.as_str()), ("User-Agent", "AtriOS/1.0")]
        };
        let url = if self.provider == AiProvider::Pollinations
            || self.base_url.ends_with("/chat/completions")
        {
            self.base_url.clone()
        } else {
            format!("{}/chat/completions", self.base_url)
        };
        let mut candidates: Vec<String> = vec![self.model.clone()];
        if self.provider == AiProvider::Gemini {
            for fb in ["gemini-3.5-flash-lite", "gemini-flash-lite-latest"] {
                if !candidates.iter().any(|c| c == fb) {
                    candidates.push(fb.to_string());
                }
            }
        }
        let mut last_err = String::from("AI returned an empty response");
        for model_name in candidates {
            if cancel() {
                return Err("request cancelled".into());
            }
            let is_helium = self.provider == AiProvider::Gemini && model_name.contains("helium");
            let max_tok = if is_skill_long {
                260.0
            } else if self.provider == AiProvider::Gemini {
                72.0
            } else {
                512.0
            };
            let mut fields = vec![
                ("model", Json::Str(model_name.clone())),
                ("messages", messages.clone()),
                ("max_tokens", Json::Num(max_tok)),
                ("temperature", Json::Num(0.7)),
            ];
            if is_helium {
                fields.push(("reasoning_effort", Json::Str("none".into())));
            }
            let payload = obj(fields);
            match https::request_json(
                &url,
                Some(&payload),
                &headers,
                self.ca_file.as_deref(),
                25,
                1024 * 1024,
                Some(cancel),
            ) {
                Ok(reply) => {
                    if let Some(raw_content) = reply
                        .get("choices")
                        .and_then(|c| match c { Json::Arr(a) => Some(a.as_slice()), _ => None })
                        .and_then(|arr| arr.first())
                        .and_then(|first| first.get("message"))
                        .and_then(|msg| msg.get_str("content"))
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && s.len() <= MAX_TEXT_BYTES)
                    {
                        let (clean_reply, emo) = extract_emotion_tag(raw_content);
                        history.push(("user".into(), query.to_string()));
                        history.push(("assistant".into(), clean_reply.clone()));
                        save_chat_history(history);
                        return Ok((clean_reply, emo));
                    }
                    last_err = format!("AI returned an empty response ({model_name})");
                }
                Err(e) => {
                    last_err = e;
                    if !last_err.contains("429") && !last_err.contains("404") {
                        return Err(last_err);
                    }
                }
            }
        }
        Err(last_err)
    }

    fn chat_atri_legacy(
        &self,
        query: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(String, String), String> {
        let context = obj(vec![
            ("source", Json::Str("atri-persona".into())),
            ("device", obj(vec![("model", Json::Str("YNDX-0053 MAX".into()))])),
        ]);
        let payload = obj(vec![
            ("text", Json::Str(query.to_string())),
            ("context", context),
        ]);
        let auth = self.auth_header();
        let headers = [("Authorization", auth.as_str())];
        let reply = https::request_json(
            &format!("{}/chat", self.base_url),
            Some(&payload),
            &headers,
            self.ca_file.as_deref(),
            30,
            1024 * 1024,
            Some(cancel),
        )?;
        let answer = reply
            .get_str("text")
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= MAX_TEXT_BYTES)
            .ok_or_else(|| "AI returned an empty or oversized response".to_string())?
            .to_string();
        let emotion = reply
            .get_str("emotion")
            .filter(|s| s.len() <= 32 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
            .unwrap_or("neutral")
            .to_string();
        Ok((answer, emotion))
    }

    pub fn synthesize(&self, text: &str, emotion: &str) -> Result<Vec<u8>, String> {
        self.synthesize_cancellable(text, emotion, &|| false)
    }

    pub fn synthesize_cancellable(
        &self,
        text: &str,
        emotion: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
        if text.trim().is_empty() || text.len() > MAX_TEXT_BYTES {
            return Err("speech text is empty or too long".into());
        }
        match self.tts_provider.as_str() {
            "local" => Err("local TTS selected".into()),
            "qwen3_free" => self.synthesize_qwen3_hf_space(text, emotion, cancel),
            "dashscope_qwen3" => self.synthesize_dashscope_qwen3(text, emotion, cancel),
            "siliconflow" => self.synthesize_siliconflow(text, emotion, cancel),
            "fish_audio" => self.synthesize_fish_audio(text, emotion, cancel),
            "openai_compat" => self.synthesize_openai_compat(text, emotion, cancel),
            "gemini" | "gemini_tts" => self.synthesize_gemini_tts(text, emotion, cancel),
            "atri" => self.synthesize_atri_legacy(text, emotion, cancel),
            _ => Err("no remote TTS configured".into()),
        }
    }

    fn synthesize_qwen3_hf_space(
        &self,
        text: &str,
        emotion: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
        let base = "https://qwen-qwen3-tts.hf.space";
        let speaker = match self.tts_voice.as_str() {
            "Serena" | "Vivian" | "Ono_anna" | "Sohee" | "Ryan" | "Aiden" | "Dylan" | "Eric" | "Uncle_fu" => {
                self.tts_voice.as_str()
            }
            _ => "Serena",
        };
        let instruct = match emotion {
            "happy" | "excited" => "Speak warmly, cheerfully and expressively in Russian.",
            "sad" => "Speak softly, gently and slightly sadly in Russian.",
            "angry" => "Speak firmly and energetically in Russian.",
            "whisper" => "Speak in a very soft, quiet whisper in Russian.",
            _ => "Speak naturally, warmly and clearly in Russian.",
        };
        let payload = obj(vec![(
            "data",
            Json::Arr(vec![
                Json::Str(text.to_string()),
                Json::Str("Russian".into()),
                Json::Str(speaker.into()),
                Json::Str(instruct.into()),
                Json::Str("0.6B".into()),
            ]),
        )]);
        let headers = [("User-Agent", "AtriOS/1.0")];
        let call_resp = https::request_json(
            &format!("{base}/gradio_api/call/generate_custom_voice"),
            Some(&payload),
            &headers,
            self.ca_file.as_deref(),
            15,
            64 * 1024,
            Some(cancel),
        )?;
        let event_id = call_resp
            .get_str("event_id")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Qwen3-TTS Space did not return event_id".to_string())?;

        let sse_bytes = https::request_bytes(
            &format!("{base}/gradio_api/call/generate_custom_voice/{event_id}"),
            None,
            &headers,
            self.ca_file.as_deref(),
            35,
            256 * 1024,
            Some(cancel),
        )?;
        let sse = String::from_utf8_lossy(&sse_bytes);
        let url_key = "\"url\": \"";
        let url_key_compact = "\"url\":\"";
        let audio_url = sse
            .find(url_key)
            .map(|i| &sse[i + url_key.len()..])
            .or_else(|| sse.find(url_key_compact).map(|i| &sse[i + url_key_compact.len()..]))
            .and_then(|rest| rest.find('"').map(|end| &rest[..end]))
            .filter(|u| u.starts_with("https://"))
            .ok_or_else(|| "Qwen3-TTS Space did not return audio URL".to_string())?;

        let wav = https::request_bytes(
            audio_url,
            None,
            &headers,
            self.ca_file.as_deref(),
            20,
            MAX_AUDIO_BYTES,
            Some(cancel),
        )?;
        if wav.len() <= 44 {
            return Err("Qwen3-TTS Space returned empty audio".into());
        }
        Ok(wav)
    }

    fn synthesize_dashscope_qwen3(
        &self,
        text: &str,
        emotion: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
        if self.tts_token.is_empty() {
            return Err("DashScope API key is missing for Qwen3-TTS".into());
        }
        let instructions = match emotion {
            "happy" | "excited" => "Speak warmly, cheerfully and expressively in Russian.",
            "sad" => "Speak softly, gently and slightly sadly in Russian.",
            "angry" => "Speak firmly and energetically in Russian.",
            "whisper" => "Speak in a very soft, quiet whisper in Russian.",
            _ => "Speak naturally and warmly in Russian.",
        };
        let voice = if self.tts_voice.is_empty() { "Cherry" } else { self.tts_voice.as_str() };
        let model = if self.tts_model.starts_with("qwen") {
            self.tts_model.as_str()
        } else {
            "qwen3-tts-flash"
        };
        let payload = obj(vec![
            ("model", Json::Str(model.into())),
            (
                "input",
                obj(vec![
                    ("text", Json::Str(text.to_string())),
                    ("voice", Json::Str(voice.into())),
                    ("language_type", Json::Str("Russian".into())),
                    ("instructions", Json::Str(instructions.into())),
                ]),
            ),
        ]);
        let auth = format!("Bearer {}", self.tts_token);
        let headers = [("Authorization", auth.as_str())];
        let reply = https::request_json(
            DASHSCOPE_TTS_URL,
            Some(&payload),
            &headers,
            self.ca_file.as_deref(),
            30,
            256 * 1024,
            Some(cancel),
        )?;
        let audio_url = reply
            .get("output")
            .and_then(|o| o.get("audio"))
            .and_then(|a| a.get_str("url"))
            .map(str::trim)
            .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
            .ok_or_else(|| "DashScope Qwen3-TTS did not return an audio URL".to_string())?;
        let audio = https::request_bytes(
            audio_url,
            None,
            &[],
            self.ca_file.as_deref(),
            30,
            MAX_AUDIO_BYTES,
            Some(cancel),
        )?;
        if audio.len() <= 64 {
            return Err("DashScope Qwen3-TTS audio was empty".into());
        }
        Ok(audio)
    }

    fn synthesize_siliconflow(
        &self,
        text: &str,
        emotion: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
        if self.tts_token.is_empty() {
            return Err("SiliconFlow API key is missing".into());
        }
        let model = if self.tts_model.contains('/') {
            self.tts_model.as_str()
        } else {
            "FunAudioLLM/CosyVoice2-0.5B"
        };
        let voice = if self.tts_voice.contains(':') {
            self.tts_voice.clone()
        } else {
            format!("{model}:anna")
        };
        let styled = if model.contains("CosyVoice") {
            match emotion {
                "happy" | "excited" => format!("С радостью и теплом <|endofprompt|>{text}"),
                "sad" => format!("Тихо и с грустью <|endofprompt|>{text}"),
                "angry" => format!("Строго и выразительно <|endofprompt|>{text}"),
                "whisper" => format!("Тихим шёпотом <|endofprompt|>{text}"),
                _ => text.to_string(),
            }
        } else {
            text.to_string()
        };
        let payload = obj(vec![
            ("model", Json::Str(model.into())),
            ("input", Json::Str(styled)),
            ("voice", Json::Str(voice)),
            ("response_format", Json::Str("mp3".into())),
        ])
        .to_string_compact();
        let auth = format!("Bearer {}", self.tts_token);
        let headers = [
            ("Authorization", auth.as_str()),
            ("Content-Type", "application/json"),
        ];
        let bytes = https::request_bytes(
            &format!("{SILICONFLOW_BASE_URL}/audio/speech"),
            Some(payload.as_bytes()),
            &headers,
            self.ca_file.as_deref(),
            30,
            MAX_AUDIO_BYTES,
            Some(cancel),
        )?;
        if bytes.len() <= 64 {
            return Err("SiliconFlow TTS returned empty audio".into());
        }
        Ok(bytes)
    }

    fn synthesize_gemini_tts(
        &self,
        text: &str,
        emotion: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
        let key = if !self.tts_token.is_empty() {
            self.tts_token.as_str()
        } else {
            self.token.as_str()
        };
        if key.is_empty() {
            return Err("Gemini TTS API key is missing".into());
        }
        let voice_name = if !self.tts_voice.is_empty()
            && self.tts_voice != "Cherry"
            && self.tts_voice != "alloy"
            && self.tts_voice != "Serena"
        {
            self.tts_voice.as_str()
        } else {
            "Aoede"
        };
        let payload = obj(vec![
            (
                "contents",
                Json::Arr(vec![obj(vec![(
                    "parts",
                    Json::Arr(vec![obj(vec![("text", Json::Str(match emotion {
                        "whisper" => format!("(говори тихим мягким шёпотом) {text}"),
                        "happy" | "excited" => format!("(говори радостно и тепло) {text}"),
                        "sad" => format!("(говори слегка обиженно и тихо) {text}"),
                        "angry" => format!("(говори твёрдо и с лёгкой обидой) {text}"),
                        _ => text.to_string(),
                    }))])]),
                )])]),
            ),
            (
                "generationConfig",
                obj(vec![
                    ("responseModalities", Json::Arr(vec![Json::Str("AUDIO".into())])),
                    (
                        "speechConfig",
                        obj(vec![(
                            "voiceConfig",
                            obj(vec![(
                                "prebuiltVoiceConfig",
                                obj(vec![("voiceName", Json::Str(voice_name.to_string()))]),
                            )]),
                        )]),
                    ),
                ]),
            ),
        ])
        .to_string_compact();
        let headers = [
            ("x-goog-api-key", key),
            ("Content-Type", "application/json"),
        ];
        let mut tts_candidates: Vec<&str> = Vec::new();
        for m in [
            GEMINI_TTS_MODEL,
            "gemini-3.8-flash-tts",
            "gemini-3.1-flash-tts-preview",
            "gemini-3.8-flash-lite-tts",
        ] {
            if !tts_candidates.contains(&m) {
                tts_candidates.push(m);
            }
        }
        static GEMINI_TTS_SKIP_UNTIL_MS: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(0);
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let skip_gemini = now_ms < GEMINI_TTS_SKIP_UNTIL_MS.load(std::sync::atomic::Ordering::Relaxed);

        let mut bytes: Option<Vec<u8>> = None;
        let mut last_err = String::from("Gemini TTS cooldown active");
        if !skip_gemini {
            for tts_model in tts_candidates {
                if cancel() {
                    return Err("request cancelled".into());
                }
                let url = format!(
                    "https://generativelanguage.googleapis.com/v1beta/models/{tts_model}:generateContent"
                );
                match https::request_bytes(
                    &url,
                    Some(payload.as_bytes()),
                    &headers,
                    self.ca_file.as_deref(),
                    3,
                    MAX_AUDIO_BYTES,
                    Some(cancel),
                ) {
                    Ok(b) => {
                        GEMINI_TTS_SKIP_UNTIL_MS.store(0, std::sync::atomic::Ordering::Relaxed);
                        bytes = Some(b);
                        break;
                    }
                    Err(e) => {
                        last_err = e;
                        // Hard 3s ceiling: immediately trip 3-min circuit breaker and switch to
                        // fast conversational fallback TTS instead of looping/hanging.
                        GEMINI_TTS_SKIP_UNTIL_MS.store(
                            now_ms.saturating_add(180_000),
                            std::sync::atomic::Ordering::Relaxed,
                        );
                        break;
                    }
                }
            }
        }
        let bytes = match bytes {
            Some(b) => b,
            None => {
                if let Ok(mp3) = fetch_google_translate_tts_ru(text, self.ca_file.as_deref(), cancel) {
                    return Ok(mp3);
                }
                return Err(last_err);
            }
        };
        let body = std::str::from_utf8(&bytes).map_err(|_| "Gemini TTS returned non-UTF8")?;
        let parsed = Json::parse(body).map_err(|_| "Gemini TTS invalid JSON")?;
        let inline = parsed
            .get("candidates")
            .and_then(|c| match c { Json::Arr(a) => Some(a.as_slice()), _ => None })
            .and_then(|a| a.first())
            .and_then(|c| c.get("content"))
            .and_then(|c| c.get("parts"))
            .and_then(|p| match p { Json::Arr(a) => Some(a.as_slice()), _ => None })
            .and_then(|a| a.first())
            .and_then(|p| p.get("inlineData"))
            .ok_or_else(|| "Gemini TTS response missing inlineData".to_string())?;
        let b64 = inline
            .get_str("data")
            .ok_or_else(|| "Gemini TTS response missing inlineData.data".to_string())?;
        let mime = inline.get_str("mimeType").unwrap_or("");
        let raw = decode_base64_simple(b64)?;
        if raw.len() <= 64 {
            return Err("Gemini TTS returned empty audio".into());
        }
        // If Gemini returned a WAV container already (e.g. audio/wav), return as-is.
        if raw.starts_with(b"RIFF") {
            return Ok(raw);
        }
        // Otherwise Gemini returned raw PCM16 (e.g. audio/L16;codec=pcm;rate=24000).
        // Parse sample rate from mimeType and wrap in a 44-byte RIFF/WAVE header.
        let sample_rate: u32 = mime
            .split(';')
            .find_map(|part| part.trim().strip_prefix("rate="))
            .and_then(|r| r.trim().parse::<u32>().ok())
            .filter(|&r| r >= 8000 && r <= 48000)
            .unwrap_or(24000);
        let data_len = raw.len() as u32;
        let mut wav = Vec::with_capacity(44 + raw.len());
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.extend_from_slice(&raw);
        Ok(wav)
    }

    fn synthesize_fish_audio(
        &self,
        text: &str,
        emotion: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
        if self.tts_token.is_empty() {
            return Err("Fish Audio API key is missing".into());
        }
        let styled = match emotion {
            "happy" | "excited" => format!("(excited) {text}"),
            "sad" => format!("(sad) {text}"),
            "angry" => format!("(angry) {text}"),
            "whisper" => format!("(whispering) {text}"),
            _ => text.to_string(),
        };
        let mut fields = vec![
            ("text", Json::Str(styled)),
            ("format", Json::Str("mp3".into())),
        ];
        if !self.tts_voice.is_empty() && self.tts_voice != "Cherry" && self.tts_voice != "alloy" {
            fields.push(("reference_id", Json::Str(self.tts_voice.clone())));
        }
        let payload = obj(fields).to_string_compact();
        let auth = format!("Bearer {}", self.tts_token);
        let headers = [
            ("Authorization", auth.as_str()),
            ("Content-Type", "application/json"),
            ("model", "s1"),
        ];
        let bytes = https::request_bytes(
            FISH_AUDIO_TTS_URL,
            Some(payload.as_bytes()),
            &headers,
            self.ca_file.as_deref(),
            30,
            MAX_AUDIO_BYTES,
            Some(cancel),
        )?;
        if bytes.len() <= 64 {
            return Err("Fish Audio TTS returned empty audio".into());
        }
        Ok(bytes)
    }

    fn synthesize_openai_compat(
        &self,
        text: &str,
        emotion: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
        if self.tts_endpoint.is_empty() {
            return Err("Custom TTS endpoint is empty".into());
        }
        validate_https_url(&self.tts_endpoint, true)?;
        let url = if self.tts_endpoint.ends_with("/audio/speech") {
            self.tts_endpoint.clone()
        } else {
            format!("{}/audio/speech", self.tts_endpoint)
        };
        let payload = obj(vec![
            ("model", Json::Str(self.tts_model.clone())),
            ("input", Json::Str(text.to_string())),
            ("voice", Json::Str(self.tts_voice.clone())),
            ("emotion", Json::Str(emotion.to_string())),
            ("response_format", Json::Str("wav".into())),
        ])
        .to_string_compact();
        let auth = format!("Bearer {}", self.tts_token);
        let headers: Vec<(&str, &str)> = if self.tts_token.is_empty() {
            vec![("Content-Type", "application/json")]
        } else {
            vec![
                ("Authorization", auth.as_str()),
                ("Content-Type", "application/json"),
            ]
        };
        let bytes = https::request_bytes(
            &url,
            Some(payload.as_bytes()),
            &headers,
            self.ca_file.as_deref(),
            30,
            MAX_AUDIO_BYTES,
            Some(cancel),
        )?;
        if bytes.len() <= 64 {
            return Err("Custom TTS returned empty audio".into());
        }
        Ok(bytes)
    }

    fn synthesize_atri_legacy(
        &self,
        text: &str,
        emotion: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
        let payload = obj(vec![
            ("text", Json::Str(text.to_string())),
            ("emotion", Json::Str(emotion.to_string())),
            ("speaker", Json::Str("AtriVoice".into())),
        ])
        .to_string_compact();
        let auth = self.auth_header();
        let headers = [
            ("Authorization", auth.as_str()),
            ("Content-Type", "application/json"),
            ("Accept", "audio/wav"),
        ];
        let wav = https::request_bytes(
            &format!("{}/tts", self.base_url),
            Some(payload.as_bytes()),
            &headers,
            self.ca_file.as_deref(),
            30,
            MAX_AUDIO_BYTES,
            Some(cancel),
        )?;
        if wav.len() <= 44 || &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
            return Err("AI TTS returned an invalid WAV file".into());
        }
        Ok(wav)
    }
}

pub fn extract_emotion_tag(raw: &str) -> (String, String) {
    let mut text = raw.trim().to_string();
    let mut detected = "neutral".to_string();
    while let Some(start) = text.find("[emotion:") {
        let after = &text[start + 9..];
        if let Some(rel_end) = after.find(']') {
            let emo = after[..rel_end].trim().to_lowercase();
            detected = match emo.as_str() {
                "happy" | "excited" => "happy",
                "sad" => "sad",
                "angry" => "angry",
                "whisper" => "whisper",
                _ => "neutral",
            }
            .to_string();
            let end = start + 9 + rel_end + 1;
            let mut next = String::with_capacity(text.len());
            next.push_str(text[..start].trim_end());
            let tail = text[end..].trim_start();
            if !next.is_empty() && !tail.is_empty() {
                next.push(' ');
            }
            next.push_str(tail);
            text = next;
        } else {
            break;
        }
    }
    (text.trim().to_string(), detected)
}

/// Extract and strip inline MCP tool calls `[tool:name(args)]` from an LLM response.
pub fn extract_mcp_tools(raw: &str) -> (String, Vec<(String, String)>) {
    let mut text = raw.to_string();
    let mut tools = Vec::new();
    while let Some(start) = text.find("[tool:") {
        let after = &text[start + 6..];
        if let Some(rel_end) = after.find(']') {
            let body = after[..rel_end].trim();
            if let Some(lp) = body.find('(') {
                let name = body[..lp].trim().to_ascii_lowercase();
                let args = body[lp + 1..]
                    .trim_end_matches(')')
                    .trim()
                    .trim_matches('"')
                    .trim_matches('\'')
                    .to_string();
                if !name.is_empty() {
                    tools.push((name, args));
                }
            } else if !body.is_empty() {
                tools.push((body.to_ascii_lowercase(), String::new()));
            }
            let end = start + 6 + rel_end + 1;
            let mut next = String::with_capacity(text.len());
            next.push_str(text[..start].trim_end());
            let tail = text[end..].trim_start();
            if !next.is_empty() && !tail.is_empty() {
                next.push(' ');
            }
            next.push_str(tail);
            text = next;
        } else {
            break;
        }
    }
    (text.trim().to_string(), tools)
}

fn read_private_json(path: &str) -> Result<Option<Json>, String> {
    let path_ref = Path::new(path);
    let metadata = match fs::symlink_metadata(path_ref) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("cannot inspect {path}: {error}")),
    };
    if !metadata.file_type().is_file() || metadata.uid() != 0
        || metadata.mode() & 0o077 != 0 || metadata.len() > MAX_CONFIG_BYTES
    {
        return Err(format!("{path} must be a root-owned private regular file"));
    }
    let text = fs::read_to_string(path_ref).map_err(|error| format!("cannot read {path}: {error}"))?;
    Json::parse(&text).map(Some).map_err(|_| format!("{path} is not valid JSON"))
}


fn percent_encode_utf8(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn fetch_google_translate_tts_ru(
    text: &str,
    ca_file: Option<&str>,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    if cancel() {
        return Err("request cancelled".into());
    }
    let trimmed: String = text.chars().take(195).collect();
    if trimmed.trim().is_empty() {
        return Err("empty tts text".into());
    }
    let url = format!(
        "https://translate.google.com/translate_tts?ie=UTF-8&tl=ru&client=tw-ob&q={}",
        percent_encode_utf8(&trimmed)
    );
    let headers = [("User-Agent", "Mozilla/5.0")];
    let audio = https::request_bytes(
        &url,
        None,
        &headers,
        ca_file,
        6,
        MAX_AUDIO_BYTES,
        Some(cancel),
    )?;
    if audio.len() < 256 {
        return Err("translate_tts returned empty audio".into());
    }
    Ok(audio)
}

fn decode_base64_simple(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err("invalid base64 in Gemini TTS audio".into()),
        };
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

