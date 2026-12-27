package com.leftymods.atrios.model

import org.json.JSONArray
import org.json.JSONObject


data class YMusicTrack(
    val id: String,
    val title: String,
    val artist: String = "",
    val album: String = "",
    val coverUrl: String = "",
    val durationMs: Long = 0L
) {
    companion object {
        fun fromJsonArray(arr: JSONArray?): List<YMusicTrack> {
            if (arr == null) return emptyList()
            return buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val id = o.optString("id", "").trim()
                    val title = o.optString("title", "").trim()
                    if (id.isNotEmpty() && title.isNotEmpty()) {
                        add(
                            YMusicTrack(
                                id = id,
                                title = title,
                                artist = o.optString("artist", ""),
                                album = o.optString("album", ""),
                                coverUrl = o.optString("cover_url", ""),
                                durationMs = o.optLong("duration_ms", 0L)
                            )
                        )
                    }
                }
            }
        }
    }
}

data class YMusicAlbum(
    val id: String,
    val title: String,
    val artist: String = "",
    val year: Int = 0,
    val trackCount: Int = 0,
    val coverUrl: String = ""
) {
    companion object {
        fun fromJsonArray(arr: JSONArray?): List<YMusicAlbum> {
            if (arr == null) return emptyList()
            return buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val id = o.optString("id", "").trim()
                    val title = o.optString("title", "").trim()
                    if (id.isNotEmpty() && title.isNotEmpty()) {
                        add(
                            YMusicAlbum(
                                id = id,
                                title = title,
                                artist = o.optString("artist", ""),
                                year = o.optInt("year", 0),
                                trackCount = o.optInt("track_count", 0),
                                coverUrl = o.optString("cover_url", "")
                            )
                        )
                    }
                }
            }
        }
    }
}


data class YMusicOrb(
    val id: String,
    val title: String,
    val subtitle: String = "",
    val mode: String = "wave",
    val query: String = "",
    val coverUrl: String = "",
    val colorHex: String = "#FF4D00"
) {
    companion object {
        fun fromJsonArray(arr: JSONArray?): List<YMusicOrb> {
            if (arr == null) return emptyList()
            return buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val id = o.optString("id", "").trim()
                    val title = o.optString("title", "").trim()
                    if (id.isNotEmpty() && title.isNotEmpty()) {
                        add(
                            YMusicOrb(
                                id = id,
                                title = title,
                                subtitle = o.optString("subtitle", ""),
                                mode = o.optString("mode", "wave"),
                                query = o.optString("query", ""),
                                coverUrl = o.optString("cover_url", ""),
                                colorHex = o.optString("color", "#FF4D00")
                            )
                        )
                    }
                }
            }
        }
    }
}

data class YMusicArtist(
    val id: String,
    val name: String,
    val coverUrl: String = "",
    val trackCount: Int = 0
) {
    companion object {
        fun fromJsonArray(arr: JSONArray?): List<YMusicArtist> {
            if (arr == null) return emptyList()
            return buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val name = o.optString("name", "").trim()
                    if (name.isNotEmpty()) {
                        add(
                            YMusicArtist(
                                id = o.optString("id", name),
                                name = name,
                                coverUrl = o.optString("cover_url", ""),
                                trackCount = o.optInt("track_count", 0)
                            )
                        )
                    }
                }
            }
        }
    }
}

data class YMusicPlaylist(
    val kind: Int,
    val title: String,
    val trackCount: Int = 0,
    val coverUrl: String = ""
) {
    companion object {
        fun fromJsonArray(arr: JSONArray?): List<YMusicPlaylist> {
            if (arr == null) return emptyList()
            return buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val title = o.optString("title", "").trim()
                    if (title.isNotEmpty()) {
                        add(
                            YMusicPlaylist(
                                kind = o.optInt("kind", i),
                                title = title,
                                trackCount = o.optInt("track_count", 0),
                                coverUrl = o.optString("cover_url", "")
                            )
                        )
                    }
                }
            }
        }
    }
}

data class YMusicGeneratedPlaylist(
    val type: String,
    val uid: Long,
    val kind: Int,
    val title: String,
    val subtitle: String = "",
    val trackCount: Int = 0,
    val coverUrl: String = ""
) {
    companion object {
        fun fromJsonArray(arr: JSONArray?): List<YMusicGeneratedPlaylist> {
            if (arr == null) return emptyList()
            return buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val title = o.optString("title", "").trim()
                    val uid = o.optLong("uid", 0L)
                    val kind = o.optInt("kind", 0)
                    if (title.isNotEmpty() && kind > 0) {
                        add(
                            YMusicGeneratedPlaylist(
                                type = o.optString("type", ""),
                                uid = uid,
                                kind = kind,
                                title = title,
                                subtitle = o.optString("subtitle", ""),
                                trackCount = o.optInt("track_count", 0),
                                coverUrl = o.optString("cover_url", "")
                            )
                        )
                    }
                }
            }
        }
    }
}

data class YMusicRemoteQueue(
    val id: String,
    val title: String,
    val deviceName: String = "",
    val modified: String = ""
) {
    companion object {
        fun fromJsonArray(arr: JSONArray?): List<YMusicRemoteQueue> {
            if (arr == null) return emptyList()
            return buildList {
                for (i in 0 until arr.length()) {
                    val o = arr.optJSONObject(i) ?: continue
                    val id = o.optString("id", "").trim()
                    if (id.isNotEmpty()) {
                        add(
                            YMusicRemoteQueue(
                                id = id,
                                title = o.optString("title", "Очередь").ifBlank { "Очередь" },
                                deviceName = o.optString("device_name", ""),
                                modified = o.optString("modified", "")
                            )
                        )
                    }
                }
            }
        }
    }
}

data class YMusicCollection(
    val loaded: Boolean = false,
    val likesCount: Int = 0,
    val dislikesCount: Int = 0,
    val likedTracks: List<YMusicTrack> = emptyList(),
    val favoriteArtists: List<YMusicArtist> = emptyList(),
    val playlists: List<YMusicPlaylist> = emptyList(),
    val likedAlbums: List<YMusicAlbum> = emptyList(),
    val generatedPlaylists: List<YMusicGeneratedPlaylist> = emptyList(),
    val remoteQueues: List<YMusicRemoteQueue> = emptyList()
) {
    companion object {
        fun fromJson(obj: JSONObject?): YMusicCollection {
            if (obj == null) return YMusicCollection()
            return YMusicCollection(
                loaded = true,
                likesCount = obj.optInt("likes_count", 0),
                dislikesCount = obj.optInt("dislikes_count", 0),
                likedTracks = YMusicTrack.fromJsonArray(obj.optJSONArray("liked_tracks")),
                favoriteArtists = YMusicArtist.fromJsonArray(obj.optJSONArray("favorite_artists")),
                playlists = YMusicPlaylist.fromJsonArray(obj.optJSONArray("playlists")),
                likedAlbums = YMusicAlbum.fromJsonArray(obj.optJSONArray("liked_albums")),
                generatedPlaylists = YMusicGeneratedPlaylist.fromJsonArray(obj.optJSONArray("generated_playlists")),
                remoteQueues = YMusicRemoteQueue.fromJsonArray(obj.optJSONArray("remote_queues"))
            )
        }
    }
}

data class YMusicStatus(
    val loggedIn: Boolean = false,
    val login: String = "",
    val displayName: String = "",
    val avatarUrl: String = "",
    val uid: Long = 0L,
    val state: String = "idle",
    val mode: String = "none",
    val station: String = "",
    val waveLabel: String = "",
    val waveSeedTitle: String = "",
    val trackId: String = "",
    val title: String = "",
    val artist: String = "",
    val album: String = "",
    val coverUrl: String = "",
    val nextTitle: String = "",
    val nextArtist: String = "",
    val nextCoverUrl: String = "",
    val prevTitle: String = "",
    val prevArtist: String = "",
    val prevCoverUrl: String = "",
    val durationMs: Long = 0L,
    val positionMs: Long = 0L,
    val seekId: String = "",
    val seekState: String? = null,
    val liked: Boolean = false,
    val repeat: Boolean = false,
    val canPrev: Boolean = false,
    val canNext: Boolean = true,
    val ynisonEnabled: Boolean = true,
    val provider: String = "yandex",
    val error: String? = null,
    val audioBass: Float = 0f,
    val audioMid: Float = 0f,
    val audioHigh: Float = 0f,
    val audioEnergy: Float = 0f,
    val audioBeat: Float = 0f,
    val seq: Long = 0L,
    val updatedMs: Long = 0L,
    val updatedTs: Long = 0L
) {
    val isActive: Boolean
        get() = state in setOf("loading", "playing", "paused")

    val providerLabel: String
        get() = when (provider.lowercase()) {
            "spotify" -> "Spotify"
            "soundcloud" -> "SoundCloud"
            "radio" -> "Интернет-радио"
            else -> "Яндекс Музыка"
        }

    companion object {
        const val OAUTH_URL =
            "https://oauth.yandex.ru/authorize?response_type=token&client_id=23cabbbdc6cd418abb4b39c32c41195d"

        fun extractAccessToken(rawInput: String): String {
            val trimmed = rawInput.trim()
            if (trimmed.isEmpty()) return ""
            val match = Regex("(?:^|[#?&])access_token=([^&\\s]+)").find(trimmed)
            if (match != null) {
                return match.groupValues[1].trim()
            }
            return trimmed
        }

        fun fromJson(obj: JSONObject?): YMusicStatus {
            if (obj == null) return YMusicStatus()
            return YMusicStatus(
                loggedIn = obj.optBoolean("logged_in", false),
                login = obj.optString("login", ""),
                displayName = obj.optString("display_name", ""),
            avatarUrl = obj.optString("avatar_url", ""),
                uid = obj.optLong("uid", 0L),
                state = obj.optString("state", "idle").ifBlank { "idle" },
                mode = obj.optString("mode", "none").ifBlank { "none" },
                station = obj.optString("station", obj.optString("active_station", "")),
                waveLabel = obj.optString("wave_label", ""),
                waveSeedTitle = obj.optString("wave_seed_title", ""),
                provider = obj.optString("provider", obj.optString("source", "yandex")).ifBlank { "yandex" },
                trackId = obj.optString("track_id", ""),
                title = obj.optString("title", ""),
                artist = obj.optString("artist", ""),
                album = obj.optString("album", ""),
            coverUrl = obj.optString("cover_url", ""),
                nextTitle = obj.optString("next_title", ""),
                nextArtist = obj.optString("next_artist", ""),
                nextCoverUrl = obj.optString("next_cover_url", ""),
                prevTitle = obj.optString("prev_title", ""),
                prevArtist = obj.optString("prev_artist", ""),
                prevCoverUrl = obj.optString("prev_cover_url", ""),
                durationMs = obj.optLong("duration_ms", 0L),
                positionMs = obj.optLong("position_ms", 0L),
                seekId = obj.optString("seek_id"),
                seekState = obj.optString("seek_state").takeIf { obj.has("seek_state") },
                liked = obj.optBoolean("liked", false),
                repeat = obj.optBoolean("repeat", false),
                canPrev = obj.optBoolean("can_prev", obj.optString("prev_title", "").isNotBlank()),
                canNext = obj.optBoolean("can_next", true),
                ynisonEnabled = obj.optBoolean("ynison_enabled", true),
                error = if (obj.isNull("error")) null else obj.optString("error").ifBlank { null },
                audioBass = obj.optDouble("audio_bass", 0.0).toFloat().coerceIn(0f, 1f),
                audioMid = obj.optDouble("audio_mid", 0.0).toFloat().coerceIn(0f, 1f),
                audioHigh = obj.optDouble("audio_high", 0.0).toFloat().coerceIn(0f, 1f),
                audioEnergy = obj.optDouble("audio_energy", 0.0).toFloat().coerceIn(0f, 1f),
                audioBeat = obj.optDouble("audio_beat", 0.0).toFloat().coerceIn(0f, 1f),
                seq = obj.optLong("seq", 0L),
                updatedMs = obj.optLong("updated_ms", obj.optLong("updated_ts", 0L) * 1000L),
                updatedTs = obj.optLong("updated_ts", 0L)
            )
        }
    }
}

