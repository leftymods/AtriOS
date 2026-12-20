# AtriOS — Актуальный стек (YNDX-00053 / Station Max)

## 1. Аудио-тракт и голосовой конвейер
- **Захват PDM (`atri_aec.c`)**: нативные `16000 Гц` (`CAP_DECIM=1`, `REF_DECIM=3`), аппаратный DC-blocker (`biquad_hpf192`) перед `libyandex_vqe.so`.
- **Wake-word (`atri-oww-host` + `atri-listener`)**:
  - **Stage 1 + 2**: `BC-ResNet` ONNX (`atri_stage1.onnx` 126 КБ + `atri_stage2.onnx` 394 КБ), встроенный C FFT + 40-bin HTK Log-Mel + CMVN.
  - **Анти-шум / анти-хлопок**: `VqeFloorGuard` (2 окна × 480 мс перед сдвигом `noise_floor`), `WakeIdleGate` (`4.4×` пик-фактор), `avg_crest < 6.5`, гистерезис 2 кадров.
  - **Stage 3**: резидентный `Vosk rec_full` (1.0 с буфер, чёрный список созвучных и командных слов, блокировка пустого вывода на громкой музыке `use_bnr && peak_rms >= 2500`).
  - **Команда «стоп» без ассистента**: гасит TTS (`atri.stop`) и дополнительно ставит активную музыку на паузу (`ymusic pause`).
  - **Детектор шёпота**: `QuietSpeech` (автокорреляция 75–400 Гц + zero-crossings + ВЧ-энергия).

## 2. Плагины (`board/yandex/station2/src/atri/plugins/`)
- `atri-listener` — аудиозахват, споттер, `QuietSpeech`, Stage-3 Vosk, barge-in и «стоп → пауза».
- `atri-router` — локальная маршрутизация интентов и быстрых команд.
- `atri-persona` — провайдер-независимый LLM-модуль (без привязки к Gemini) с `ConversationContext` (30 реплик / 24 КБ, RAM) и квитанциями выполненных инструментов.
- `atri-tts` — локальный синтез речи и прерывание по `atri.stop`.

## 3. Общие модули `atri-plugin-sdk`
- `voice_dsp.rs` — `QuietSpeech`, `SpeakerClassifier` (YIN F0 с DC-removal, ZCR-фильтром и параболической интерполяцией), `BargeOnsetWindow`, `VqeFloorGuard`, `WakeIdleGate`, `RoomMeasurement` (Goertzel 100/225/1000 Гц).
- `hw_policy.rs` — кривые громкости **SY6045S / TAS5825M** + ночной режим (`floor_db` / `blend_pct`), `loopback_source_for_revision`, `led_ring_policy` (`fb4`), `rtw_sdio_heal` (`88x2es`).
- `net_policy.rs` — реестр **Smart DNS / DoH**, чистая логика `MusicRouter`, Zigbee IEEE/TC Key хелперы, фрейминг **Wyoming Protocol** (`:10700`).
- `ai_engine.rs` — `AiErrorKind`, `LiveEventKind`, `ToolCall`, провайдер-независимый `cloud_chat_endpoint` (OpenAI / DeepSeek / GLM / Qwen / OpenRouter / Groq), `ConversationContext`.
- `music_services.rs` — вход в Яндекс Музыку по коду (**`ya.ru/device`**), **24 станции интернет-радио**, хелперы **SoundCloud**.
- `system_utils.rs` — `compute_spectrum_16k` (24 полосы Гёрцеля для эквалайзера `/dev/fb1` и кольца `/dev/fb2`), `DaemonInstanceLock` (POSIX `F_WRLCK`), `PERSONA_PRESETS`.

## 4. Android-приложение (`MainlineAtriOS-app`, зеркало `F:\MyApplication`)
- Раздел **Интеграции → Музыка**: раскрываемая шторка со всеми музыкальными сервисами (**Яндекс Музыка** с входом «По коду» `ya.ru/device` / WebView, **Spotify Connect** заглушка, **SoundCloud**, **Интернет-радио 24 станции**, **AirPlay 2**).
- Встроенный эквалайзер колонки (без отдельного плагина `atri-dsp-studio`).
