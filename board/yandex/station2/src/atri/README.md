# Atri voice runtime (OVOS-compatible Rust services)

This workspace builds the voice-assistant runtime for the AArch64 station image.
The product/runtime is Atri; OVOS identifies the compatible message format and
the upstream architecture being ported. The voice stack and station plugins run
as Rust services; Python OVOS packages are not executed on the station.

The MessageBus source is vendored from
OscillateLabsLLC/ovos-rust-messagebus, a Rust implementation linked by the official
OpenVoiceOS ovos-messagebus project. Its upstream Apache-2.0 license and project
documentation are kept in messagebus/.

The signed beta OTA installs a loopback-only WebSocket bus, a Rust supervisor,
and four independent Rust service plugins. Together they cover audio capture,
wake phrase, VAD, local STT, local intents/skills, HTTPS Persona, TTS, audio
playback, and station indicators. The listener consumes `atri-aec --dual-vqe`
at 16 kHz and emits OVOS-compatible wake-word, recording, utterance,
audio-output, and stop events. Free-form text goes to the configured HTTPS
`/chat` endpoint; speech comes from `/tts` or local eSpeak fallback.

OTA builds stage the pinned AArch64 Vosk runtime and Russian small model in the
signed bundle, so the listener does not silently depend on a manually installed
model. The Vosk runtime/model and their Apache-2.0 license are documented in
`VOSK-ASSETS.txt` on the device.

Plugins are separate bus-connected services. The station manager validates
root-owned manifests, setting types/ranges, and AArch64 ELF binaries. The app
can toggle installed plugins, edit manifest-declared settings, and inspect
readiness, restarts, and errors. Setting changes restart services that cache
configuration. Code is installed only through a verified signed OTA.

A plugin process runs with the firmware's service privileges. The manifest
capability list describes which OVOS role it provides; it is not a Linux
sandbox. Only plugins shipped by a verified firmware package should be enabled.


### Wake word on Station Max

The default wake word is “Алиса”, detected by the bundled OEM Yandex Station spotter model. Vosk is used only to transcribe speech after a spotter hit. The OTA includes the original “Алиса” activation model but no trained “Атри” acoustic model. With “Атри” selected, wake detection fails closed and reports the missing model instead of falling back to Vosk. A compatible trained model must be installed at /usr/share/atrios/models/spotter/activation/atri.

### OEM VQE on Station Max (verified on hardware, v1.19.0-beta.13)

 runs the OEM  engine (, 7-mic , , NEON Kalman AEC,  BNR, +12 dB PDM gain matching OEM ) via  inside the isolated Bionic runtime, feeding clean  directly to  (). Far-field wake detection verified on live YNDX-0053 hardware (only far-field whisper remains to tune).

### OEM VQE on Station Max (verified on hardware, v1.19.0-beta.13)

`atri-aec --dual-vqe` runs the OEM `libyandex_vqe.so` engine (`yandexstation_2_rev1`, 7-mic `CIRC_6_PLUS_1_R425`, `DELAY_SUM`, NEON Kalman AEC, `STEREO_KALMAN` BNR, +12 dB PDM gain matching OEM `mixer_paths.xml`) via `/usr/lib/atrios/atri-vqe-host` inside the isolated Bionic runtime, feeding clean `vqe` directly to `/usr/lib/atrios/atri-spotter-host` (`alisa`). Far-field wake detection verified on live YNDX-0053 hardware (only far-field whisper remains to tune).

## Модули tri-plugin-sdk

- oice_dsp.rs, hw_policy.rs, 
et_policy.rs, i_engine.rs, music_services.rs, system_utils.rs (compute_spectrum_16k, DaemonInstanceLock, PERSONA_PRESETS).
