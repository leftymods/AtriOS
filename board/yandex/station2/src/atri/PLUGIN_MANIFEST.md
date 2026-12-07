# Atri Rust plugin manifest

The runtime uses the OVOS MessageBus envelope and event names where they fit,
with native Rust services instead of loading Python plugins on the station.
This is a Rust port of selected OVOS stack roles; Python plugin packages are
not executable in this runtime.

Each installed plugin has one root-owned JSON manifest under
`/usr/share/atrios/ovos/plugins.d` and one AArch64 executable under
`/usr/lib/atrios/ovos/plugins`. Both are shipped in the signed firmware OTA.
The app can enable, disable, inspect and configure installed plugins. Plugin
code is installed or updated only with a verified OTA; Bluetooth settings do
not download or execute code.

```json
{
  "schema": 1,
  "id": "example-plugin",
  "name": "Example plugin",
  "version": "0.1.0",
  "api_version": 1,
  "binary": "example-plugin",
  "capabilities": ["intent"],
  "default_enabled": false,
  "settings": [
    {
      "key": "enabled_feature",
      "label": "Enable feature",
      "description": "Optional short help text.",
      "kind": "boolean",
      "default": true
    }
  ]
}
```

Setting kinds are `boolean`, `integer`, `choice`, and `text`. Integer settings
must declare `min` and `max`; choice settings declare `{ "value", "label" }`
entries in `choices`. Text can declare `max_length` (up to 4096). Mark
credentials with `"secret": true`, an empty default and a suitable
`max_length`. Secrets are stored mode `0600`, and the manager returns only a
masked value to the app. The station validates each value against its installed
manifest before saving it.

Supported capabilities describe plugin roles: `audio.capture`,
`audio.playback`, `wake_word`, `vad`, `stt`, `tts`, `intent`, `persona`,
`transformer`, and `word_correction`. They are descriptive; the manager does
not provide OS-level process sandboxing. Binaries receive a clean environment,
run with the manager service privileges, and connect only to the loopback message
bus under the current service policy.

Persistent enable state and settings live under `/var/lib/atrios/ovos/`.
Changes are picked up by the running supervisor within two seconds; setting
changes restart the plugin set so services that cache configuration apply it.
Use `atrios-ovos-plugin-manager --list`, `--validate`, `--enable ID`,
`--disable ID`, and `--set-setting ID KEY VALUE` for local diagnostics.
