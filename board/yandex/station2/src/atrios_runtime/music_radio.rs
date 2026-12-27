use std::sync::atomic::AtomicUsize;

use crate::ymusic::YMusicStatus;

pub(crate) const RADIO_PRESETS_MP3: &[(&str, &str)] = &[
    ("Европа Плюс", "http://ep256.hostingradio.ru:8052/europaplus256.mp3"),
    ("Русское Радио", "https://rusradio.hostingradio.ru/rusradio128.mp3"),
    ("Хит FM", "https://hitfm.hostingradio.ru/hitfm128.mp3"),
    ("Маруся ФМ", "https://listen.vdfm.ru:8000/marusya"),
    ("Mixadance FM", "https://stream.mixadance.fm/mixadance"),
    ("Наше Радио", "http://nashe1.hostingradio.ru/nashe-128.mp3"),
    ("Русский Рок", "http://rock.volna.top/RusRock"),
    ("Relax FM Chillout", "https://pub0101.101.ru/stream/trust/mp3/128/24"),
    ("Relax FM Smooth Jazz", "https://pub0201.101.ru/stream/trust/mp3/128/31"),
    ("Ретро ФМ", "http://retroserver.streamr.ru:8043/retro128"),
    ("Радио 7 на семи холмах", "http://radio7server.streamr.ru:8040/radio7256.mp3"),
    ("Шансон Радио", "http://chanson.hostingradio.ru:8041/chanson128.mp3"),
    ("Дорожное радио", "http://dorognoe.hostingradio.ru:8000/dorognoe"),
    ("Радио Маяк", "http://icecast.vgtrk.cdnvideo.ru/mayakfm_mp3_192kbps"),
    ("Вести FM", "https://icecast-vgtrk.cdnvideo.ru/vestifm_mp3_192kbps"),
    ("Lofi 24/7", "http://usa9.fastcast4u.com/proxy/jamz?mp=/1"),
    ("Radio Paradise", "http://stream-uk1.radioparadise.com/mp3-192"),
    ("Classic Vinyl HD", "https://icecast.walmradio.com:8443/classic"),
    ("Радио Ваня", "https://icecast-radiovanya.cdnvideo.ru/radiovanya"),
    ("Radio Record", "https://radiorecord.hostingradio.ru/rr_main96.aacp"),
    ("DFM Russian Dance", "https://dfm-dfmrusdance.hostingradio.ru/dfmrusdance96.aacp"),
    ("DFM Дискач 90-х", "https://dfm-disc90.hostingradio.ru/disc9096.aacp"),
    ("Радио Монте-Карло", "https://mc-mcgold.hostingradio.ru/mcgold96.aacp"),
    ("Юмор FM", "http://pub0101.101.ru:8000/stream/air/aac/64/102"),
    ("Авторадио", "http://23.105.238.4/gpm-avtoradio495.aacp"),
    ("Серебряный Дождь", "https://silverrain.hostingradio.ru/silver128.mp3"),
    ("Бизнес FM", "https://bfm.hostingradio.ru:9075/fm"),
    ("Радио Максимум", "https://maximum.hostingradio.ru/maximum96.aacp"),
    ("Радио Джаз", "https://nashe1.hostingradio.ru/jazz-256"),
];

pub(crate) static RADIO_PRESET_IDX: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn sync_radio_neighbors(st: &mut YMusicStatus, idx: usize) {
    let n = RADIO_PRESETS_MP3.len();
    let i = idx % n;
    let prev = (i + n - 1) % n;
    let next = (i + 1) % n;
    st.track_id.clear();
    st.album.clear();
    st.cover_url.clear();
    st.prev_cover_url.clear();
    st.next_cover_url.clear();
    st.queue_ids.clear();
    st.queue_index = 0;
    st.liked = false;
    st.title = RADIO_PRESETS_MP3[i].0.into();
    st.artist = "Интернет-радио".into();
    st.prev_title = RADIO_PRESETS_MP3[prev].0.into();
    st.prev_artist = "Радио".into();
    st.next_title = RADIO_PRESETS_MP3[next].0.into();
    st.next_artist = "Радио".into();
    st.can_prev = true;
    st.can_next = true;
}
