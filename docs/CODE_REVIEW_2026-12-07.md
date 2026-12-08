# AtriOS Control — технический разбор приложения

**Дата:** 07.12.2026
**Коммит:** `e1cbb07` (импорт исходников + апгрейд toolchain)
**Исходники:** `leftymods/AtriOS`, ветка `beta-app`, коммит `1f0b286` = тег `app-v2.9.4`
**Версия:** 2.9.4 (`versionCode 2090499`)
**Toolchain:** Gradle 9.9.3 · AGP 9.5.3 · Kotlin 2.5.0 · Compose BOM 2026.12.00 · compileSdk 37.1 · targetSdk 37 · minSdk 26 · JDK 17 source/target

Разбор сделан в 4 разрезах (архитектура/состояние, безопасность/сеть, UI/UX/Compose, сборка/CI) + ручные проверки, `lintDebug`, unit-тесты и инспекция APK (`aapt2`, `apksigner`, `keytool`). Код приложения не изменялся — только чтение и анализ.

Легенда приоритетов:

- **P0** — блокер выпуска: безопасность, потеря данных, неработающий релиз.
- **P1** — high: ломает UX или сопровождение, чинить в ближайших итерациях.
- **P2** — medium/low: техдолг, полировка, оптимизация.

---

## 1. Резюме

Приложение функционально богатое (Bluetooth SPP, OTA, Яндекс Музыка, таймеры, будильники, LED, ИИ-настройки, Wi-Fi), но построено как один монолит: вся логика и всё состояние — в `MainActivity.kt` (~3,5 тыс. строк), без ViewModel, навигации и `rememberSaveable`. Безопасность релизного канала фактически отсутствует: ключ подписи лежит в репозитории, CI публикует `debuggable`-APK, автообновление не проверяет ни хеш, ни подпись, а OAuth-токен и Wi-Fi-пароль уходят в relay открытым JSON.

### Метрики

| Показатель | Значение |
|---|---|
| `MainActivity.kt` | ~3 535 строк, 68 `mutableStateOf`, 103 `remember`, 25 `LaunchedEffect`, 20 `scope.launch`, 18 атомиков |
| `rememberSaveable` / ViewModel / `SavedStateHandle` | **0** |
| Русские литералы в Kotlin | **642**; в `strings.xml` только `app_name` |
| `contentDescription` в UI-пакете | 0 осмысленных (описания либо `null`, либо неверные) |
| Иконок из `material-icons-extended` | 58 уникальных |
| Cold start (debug, эмулятор) | **4,4 с** |
| APK debug | **21,5 МБ** (21,0 МБ по `aapt2`), 58 МБ несжатого dex |
| Lint | 0 ошибок, **48 предупреждений** (15 UseKtx, 14 UnusedResources, 9 ModifierParameter, 2 UnusedAttribute, 2 MonochromeLauncherIcon, 2 ObsoleteSdkInt, 2 VectorPath, 2 AutoboxingStateCreation) |
| Тесты | 2 файла, 11 тестов, все проходят |
| Пустые `catch` | 13 |
| `!!` | 3 |
| `System.currentTimeMillis()` | 32 |

---

## 2. P0 — блокеры выпуска

| ID | Проблема | Где | Что делать |
|---|---|---|---|
| **P0-1** | **CI сломан после апгрейда.** Workflow ставит Gradle `8.11` и вызывает системный `gradle`; AGP 9.5.3 требует ≥ `9.6.0` — релиз падает до компиляции | `.github/workflows/release-app.yml:26-28,37` | Убрать `gradle-version: '8.11'`, вызывать `./gradlew` (9.9.3), добавить `android-actions/setup-android` под `platforms;android-37`/`build-tools;37.0.0`, сделать `gradlew` исполняемым |
| **P0-2** | **Релиз подписан публичным ключом и `debuggable`.** `app/atrios-signing.jks` в git, пароли `atrios2026` в коде, CI собирает `assembleDebug` и публикует `app-debug.apk`. Сертификат SHA-256 `12:19:46:…:85:82:90` известен всем | `app/build.gradle.kts:19-25`, `app/atrios-signing.jks`, workflow | Ротировать ключ; убрать `.jks` из рабочего дерева **и истории**; секреты в GitHub Secrets; `assembleRelease` с `isMinifyEnabled`/`isShrinkResources`; проверять `debuggable=false` и `apksigner verify` в CI |
| **P0-3** | **Автообновление без проверки целостности.** `isValidApkFile` проверяет только ZIP-магию и размер; SHA-256 из GitHub игнорируется; установщик запускается сам при старте и каждые 30 минут | `AppUpdater.kt:39-52,180-205`, `MainActivity.kt:550-567` | Публиковать `.sha256` и проверять его; сравнивать подпись скачанного APK с установленной (`GET_SIGNING_CERTIFICATES`); ставить только по явному тапу, проверку — в WorkManager с `UNMETERED` |
| **P0-4** | **Утечка секретов через relay и подделываемый handshake.** `ymusic_login` отправляет OAuth-токен, `wifi_connect` — Wi-Fi пароль простым JSON; любое SPP-устройство, ответившее `{"type":"status"}`, считается колонкой, и через 1.2 с ему отправляется сохранённый токен; при сбое secure SPP включается insecure RFCOMM | `BtControlClient.kt:355-444,938,1414,1472`, `MainActivity.kt:789` | Запретить `ymusic_login`/`wifi_connect` в relay-транспорте; принимать устройство только после challenge-response с pinning; не слать токены по insecure-линку |
| **P0-5** | **Тихая потеря данных.** Битый JSON колонок → `emptyList()` → следующее сохранение затирает всех; битый vault → пустой vault и заливка на сервер; **любая** ошибка Keystore (включая транзиентную) удаляет секреты | `SpeakerStorage.kt:42,81`, `AtriAccountClient.kt:266`, `KeystoreSecretStore.kt:196`, `MainActivity.kt:2706` | Различать «нет данных» и «повреждено» (`Result`), не перезаписывать нечитаемое, хранить бэкап строки; чистить секрет только при `AEADBadTagException`/`KeyPermanentlyInvalidatedException`; показывать реальный результат записи |
| **P0-6** | **OAuth WebView принимает токен из любого URL.** `checkUrl` проверяет только `url.contains("access_token=")`; нет allowlist хоста, redirect URI и `state`; JS и DOM storage включены, навигация наружу не ограничена | `IntegrationsScreen.kt:497-561`, `SpeakerModels.kt:702` | Проверять точный хост/redirect + `state`; перейти на authorization-code + PKCE с custom scheme; чистить cookies/history после логина |

---

## 3. Разрез A — архитектура и состояние

| ID | Приоритет | Находка |
|---|---|---|
| A1 | P1 | `SpeakerStorage.kt:81-93` — результат `putSecret` игнорируется, UI пишет «Relay сохранён» даже при неудачной записи. → Возвращать `Result`, менять UI-состояние только после подтверждённой записи. |
| A2 | P1 | `KeystoreSecretStore.kt:196-209` — любое исключение удаляет секрет. → Удалять только при ошибке аутентификации AEAD, остальные ошибки — «временно недоступно». |
| A3 | P1 | `SpeakerStorage.kt:42-52` — повреждённый JSON → пустой список → перезапись. → Sealed-результат загрузки, запрет `saveAll` над нечитаемым блобом. |
| A4 | P1 | `AtriAccountClient.kt:266` + `MainActivity.kt:1093` — битый vault кэш → пустой vault → автосохранение на сервер, теряются токены. → Fail-closed, блокировать `saveVault` пока vault нечитаем. |
| A5 | P1 | `MainActivity.kt:409-548` — 68 состояний в корневом composable, ничего не переживает смерть процесса; `configChanges` маскирует поворот. → ViewModel + `StateFlow`, `SavedStateHandle` для навигации, убрать `configChanges`. |
| A6 | P1 | `MainActivity.kt:399-3565` — один composable на 3 166 строк владеет всеми экранами и действиями. → `ui/screens/*`: Home, Speaker, SpeakerSettings, AppSettings, Integrations; `AtriOSApp` — оболочка ~150 строк. |
| A7 | P1 | `MainActivity.kt:575-615 vs 655-679` — два разных merge-пути YMusic (seq, pending play, rejected track) на 8 атомиках; поведение зависит от порядка колбэков. → Один чистый `reduceYMusic(current, incoming, pending, now)` + тесты. |
| A8 | P1 | `MainActivity.kt:447,506-511,608-643,771-787` — громкость в 5 местах (`sliderVol`, `status.volume`, `pendingVolRef`, `latestSliderPctRef`, `lastVolumeSentPctRef`) с разными окнами 120–3500 мс. → `VolumeController`: одно желаемое + одно подтверждённое значение, один reconcile. |
| A9 | P1 | `MainActivity.kt:412,723-752,985-1036`, `BtControlClient.kt:338-430,1167` — состояние соединения размазано между UI и транспортом и определяется по русским строкам; busy-wait `while (!connected) delay(100)`. → `sealed ConnectionState` + `ConnectionController`, типизированные события вместо текста. |
| A10 | P2 | `MainActivity.kt:364,472,766,1495` — расшифровка Keystore и парсинг JSON в композиции/на main-потоке, включая миграцию токенов. → `suspend` + `Dispatchers.IO`, загрузка один раз во `viewModelScope`. |
| A11 | P2 | `PlaybackTimeline.kt:8` + `SpeakerModels.kt:739` — `seek_state: null` превращается в `""`, seek всегда ждёт 30×350 мс; транзиентный статус даёт `REPLACED` без фидбэка. → `!obj.isNull(...)`, `WAITING` вместо `REPLACED`. |
| A12 | P2 | `MainActivity.kt:801-815,939-947,1110-1122` — четыре конкурирующих поллера (350/800/700/1500 мс) плюс автоопрос после команд. → Один `PlaybackPoller` с политикой по состоянию. |
| A13 | P2 | `MainActivity.kt:550-567`, `AppUpdater.kt:119-214` — автоскачивание и установщик каждые 30 минут без согласия, ошибки проглатываются. → Пользовательский сценарий, WorkManager, показ ошибок. |
| A14 | P2 | `AppUpdater.kt:200` — прогресс на main каждые 16 КБ (~1250 переключений на 20 МБ). → Throttle/`StateFlow` с `sample`/`conflate`. |
| A15 | P2 | `MainActivity.kt:2043-2052`, `BtControlClient.kt:1334` — оптимистично добавленный таймер затирается следующим снапшотом. → Pending-overlay или refetch после ack. |
| A16 | P2 | `BtControlClient.kt:820-841` — ошибки видны только для части команд и глобально throttled до 1/6 с; падения Wi-Fi/EQ/seek теряются. → `Result` из команд, канал ошибок в ViewModel, состояние отказа на карточке. |
| A17 | P2 | `MainActivity.kt:2724-2733`, `BtControlClient.kt:70` — фильтры лога живут в `guardedItem` и сбрасываются при скролле; слушатель лога — одна глобальная лямбда. → Поднять состояние, отдавать лог через `StateFlow`/`SnapshotStateList`. |
| A18 | P2 | `BtControlClient.kt:61-68` — `SimpleDateFormat` и счётчики используются из BT/relay/main без синхронизации. → Форматтер на вызов (или ThreadLocal), `AtomicLong`/`synchronized`. |
| A19 | P2 | `MainActivity.kt:1168-1199,1823-1832,2870-2988,3204-3206` — цвета-литералы мимо темы; зелёный `0xFF4ADE80` дублируется в 6 файлах. → Семантические токены (`SemanticColors`). |
| A20 | P2 | `MainActivity.kt:397` — `@SuppressLint("MissingPermission")` на весь файл; доступ к `bondedDevices`/`getRemoteDevice` не везде проверяет `hasPerms`. → Точечные аннотации, единый permission-checked helper. |
| A21 | P2 | `MainActivity.kt:497`, `AtriHomeHubScreen.kt:760`, `MainActivity.kt:1716` — мёртвое `showBigPlayer`, `pluralizeDevice(count) = "устр"` (даёт «1 устр»), повторное чтение `activeDevice!!`. → Удалить, реализовать плюрализацию, закешировать в `val`. |
| A22 | P2 | `MainActivity.kt:3579-3606` — `OfflineGuardBox` делает всю карточку инертной, включая локальные настройки (relay, тема, аккаунт). → Отключать только команды, требующие связи. |
| A23 | P2 | `PlaybackTimelineTest.kt`/`KeystoreSecretStoreTest.kt` — нет тестов на connection flow, YMusic merge, volume, storage, account. → Выносить редьюсеры/контроллеры и тестировать как `PlaybackTimeline`. |
| A24 | P2 | `MainActivity.kt:146-186` — копирайт и иконки в enum'ах, логика ветвится по отображаемому тексту. → Строки в ресурсы, enum — чистые ID. |
| A25 | P2 | `MainActivity.kt:685-686` + `BtControlClient.kt:1334` — оптимистичные таймеры/будильники перетираются полными снапшотами. → Overlay pending-операций или авторитетный refetch. |

---

## 4. Разрез S — безопасность, приватность, сеть

| ID | Приоритет | Находка |
|---|---|---|
| S1 | P0 | `app/build.gradle.kts:19-25`, `app/atrios-signing.jks`, workflow — ключ подписи и пароли в git; релиз = debug APK. → См. P0-2. |
| S2 | P0 | `AppUpdater.kt:39-52,180,205`, `MainActivity.kt:550-567` — нет проверки хеша/подписи, автоустановка. → См. P0-3. |
| S3 | P0 | `BtControlClient.kt:938,1136,710-737` — OAuth-токен и Wi-Fi PSK уходят в relay JSON; оператор relay видит учётные данные. → Запретить эти команды в relay или шифровать внутри E2EE-сессии. |
| S4 | P0 | `BtControlClient.kt:355-444,1472`, `MainActivity.kt:789`, `AtriBleScanner.kt:26-57` — handshake = проверка формы JSON; MAC в BLE-рекламе не аутентифицирован; токен уходит автоматически. → Challenge-response с pinning до любого обмена секретами. |
| S5 | P0 | `BtControlClient.kt:1472-1490,225` — `relay_info` от устройства перезаписывает gateway/token (проверка только `startsWith("https://")`), конфиг сохраняется и переживает рестарт. → Allowlist хоста, подтверждение пользователя, не принимать токен для чужого gateway. |
| S6 | P1 | `BtControlClient.kt:287-313,1414` — fallback на insecure RFCOMM и reflection-сокет; по нему идут токены и TOFU-pinning. → Требовать secure/bonded линк для секретов и pinning. |
| S7 | P0 | `IntegrationsScreen.kt:497-561` — OAuth WebView без проверки хоста/redirect/state; implicit flow, токен во фрагменте. → См. P0-6. |
| S8 | P1 | `MainActivity.kt:550-567,3316` — проверка/скачивание/установщик без согласия; при отсутствии «неизвестных источников» попытка считается успешной. → Только уведомление + ручная установка. |
| S9 | P1 | `AtriAccountClient.kt:109,166-193`, `BtControlClient.kt:649-687` — нет certificate pinning для `ai.leftymods.tech` и relay; принимается любой системный CA. → `network_security_config` с backup-pin. |
| S10 | P1 | `BtControlClient.kt:206-217,1450`, `E2eeCrypto.kt:218-257` — MAC покрывает только `nonce||ct`, нет счётчика/сессии; возможен replay `term_e2ee_*`. → Счётчик + session id + окно повторов + привязка к request id. |
| S11 | P1 | `BtControlClient.kt:360,378,452,700,726`, `AppUpdater.kt:76,135`, `AtriAccountClient.kt:187` — `readLine()`/`readText()` без лимита; hostile device/relay может вызвать OOM. → Лимит кадра/тела 64 КБ, проверка `Content-Length`. |
| S12 | P1 | `E2eeCrypto.kt:32-142,212-257` — самописные X25519/ChaCha20, тесты только round-trip и tamper. → Взять Tink/BouncyCastle или добавить векторы RFC 7748/8439. |
| S13 | P1 | `KeystoreSecretStore.kt:196-210` — см. A2 (удаление секрета при любой ошибке). |
| S14 | P1 | `KeystoreSecretStore.kt:52-58`, `AtriAccountClient.kt:118-122`, `SpeakerStorage.kt:23-30` — синхронный `commit()` и миграция Keystore на main при старте. → `apply()`/DataStore, миграция в фоне. |
| S15 | P1 | `BtControlClient.kt:591-603,801-836` — 401/403 relay выглядят как «нет связи» и ретраятся бесконечно. → Останавливать опрос, показывать «токен недействителен». |
| S16 | P1 | `BtControlClient.kt:114,730,813`, `MainActivity.kt:2832` — debug-лог без редакции (тело ответов, gateway, device id) и с копированием в буфер. → Редактировать секреты, ограничить буфер, подтверждать копирование. |
| S17 | P1 | `AppUpdater.kt:189-203` — нет лимита размера скачиваемого APK. → Жёсткий максимум + `release.apkSize`, удаление `.part` при превышении. |
| S18 | P1 | `AppUpdater.kt:229-244` — неявный `ACTION_VIEW` для APK; сторонний обработчик получает доступ. → `PackageInstaller.Session` или явный installer, реальный результат. |
| S19 | P1 | `BtControlClient.kt:1408-1421`, `SpeakerStorage.kt:148-158` — TOFU-pin без подтверждения, хранится в обычных prefs. → Показ fingerprint, pin в Keystore-store, сброс. |
| S20 | P1 | `MainActivity.kt:990-1053` — автоподключение к любому bonded-устройству с «Atri» в имени. → Только сохранённые MAC после аутентифицированного handshake. |
| S21 | P2 | `BtControlClient.kt:1292-1313,1450` — массивы/hex из JSON устройства парсятся без лимитов. → Ограничить длины массивов и размер ct/iv/mac. |
| S22 | P2 | `BtControlClient.kt:748,766-818` — неидемпотентные команды (`ymusic_play`, `set_alarm`, `wifi_connect`) ретраятся до 3 раз. → Request id + дедуп на колонке или single-attempt. |
| S23 | P2 | `BtControlClient.kt:1287-1492` — текст ошибок устройства показывается как доверенный (фишинг). → Маппинг в локальные строки, пометка «от устройства». |
| S24 | P2 | `AtriAccountClient.kt:311-321` — username в query string, сырой текст ошибки сервера в UI. → POST, маппинг кодов ошибок. |
| S25 | P2 | `AtriAccountClient.kt:134-141` — `PBEKeySpec`, пароль и производные ключи не зануляются. → Очистка в `finally`, зануление массивов. |

---

## 5. Разрез U — UI/UX, доступность, Compose

| ID | Приоритет | Находка |
|---|---|---|
| U1 | P1 | `Theme.kt:286`, `AtriHomeScreen.kt:81-84` — `LocalRippleConfiguration = null` отключает ripple везде; у blob-а `indication = null`, замены (scale/alpha) нет. → Вернуть ripple или явный press-state. |
| U2 | P1 | `MainActivity.kt:487-546` — **0 `rememberSaveable`**; вкладки, открытая колонка, страницы настроек, шиты и диалоги теряются при повороте/смерти процесса. → `rememberSaveable` для навигации и форм. |
| U3 | P1 | `AddSpeakerSheet.kt:373`, `DevicePickerSection.kt:127`, `ControlsCards.kt:588-708`, `IntegrationsScreen.kt:318-433` — удаление колонки, будильника, таймеров, логаут без подтверждения (подтверждён только reboot). → Один `ConfirmDestructiveDialog` на все пути. |
| U4 | P1 | `AtriHomeScreen.kt:256-320`, `AtriHomeHubScreen.kt:679-700`, `AtriStyleComponents.kt:87-380` — кнопки 32–42dp, seekbar высотой 20dp, back 40dp. → Минимум 48dp, не фиксировать высоту seekbar. |
| U5 | P1 | `strings.xml` — только `app_name`; 642 литерала, все ошибки/пустые состояния/статусы в коде. → Ресурсы + `pluralStringResource`. |
| U6 | P1 | `ControlsCards.kt:493-1070`, `EqualizerSheet.kt:175` — `Locale.US` и локаль по умолчанию в `%02d`/`%+.1f`. → Locale-aware форматтеры. |
| U7 | P1 | Весь `ui`-пакет — нет семантики: ни heading, ни `stateDescription`, ни `role`; у blob нет описания; слайдеры EQ без описания; `AtriSwitchRow` — два пересекающихся таргета. → Семантика и единый toggleable-узел. |
| U8 | P1 | `AtriStyleComponents.kt:108-275` — фиксированные `lineHeight` и 56 мест 9–12sp, 26 `maxLines = 1`; при 150–200% шрифта текст обрезается. → Типографика в теме, минимум 12–13sp, убрать лишние `maxLines`. |
| U9 | P1 | `BlobShader.kt:264-297` — бесконечный `withFrameNanos` fullscreen-шейдер даже при `isPlaying == false`. → Пауза вне экрана/при паузе, учёт reduced-motion. |
| U10 | P1 | `AtriHomeHubScreen.kt:763-876` — looping `MediaPlayer` + `TextureView` без паузы в фоне; mutable-ref вместо `DisposableEffect`. → Пауза по lifecycle, корректный dispose. |
| U11 | P2 | `ControlsCards.kt:381-389` — тикер раз в секунду рекомпозирует всю карточку таймеров без паузы в фоне. → Один hoisted clock с lifecycle. |
| U12 | P2 | `AtriHomeHubScreen.kt:209-421` — жёсткий `chunked(2)`, нет WindowSizeClass; на планшетах карточки растянуты. → Адаптивные 2/3/4 колонки. |
| U13 | P2 | `MainActivity.kt:415-423,531,719,813,1672` — ошибки только в автоскрывающемся snackbar, без inline-состояния и retry; `OfflineGuardBox` просто гасит контент до 0.42 alpha. → Inline-ошибки, объяснение и повтор. |
| U14 | P2 | `OtaCard.kt:22-329` vs `444-820` — ~370 строк дублируются, включая поллеры 6/60 с; копии уже разошлись. → Один параметризованный composable. |
| U15 | P2 | 25 цветов-литералов (`#4ADE80`, `#FBBF24`, `#9A9EAE`, `Color.White`, тёмный snackbar) мимо темы и LIGHT-режима. → Семантические токены. |
| U16 | P2 | `Theme.kt:177-178` — `fromId("oled_pure")` возвращает `STATION_SLATE`, палитра OLED недостижима; неизвестный id молча даёт `YANDEX_ORIGINAL`. → Исправить маппинг, безопасный дефолт. |
| U17 | P2 | `AtriHomeHubScreen.kt:62,155-159,760` — `pluralizeDevice` всегда «устр» («1 устр»); офлайн-колонке пишется «Без комнаты», сохраняя комнату. → Плюрализация, не перетирать комнату. |
| U18 | P2 | `AddSpeakerSheet.kt:98-233` — убран drag handle, бесконечная пульсация без reduced-motion, `scanError!!` — потенциальный краш. → Вернуть handle, гейт анимации, убрать `!!`. |
| U19 | P2 | `IntegrationsScreen.kt:168`, `OtaCard.kt:33-37` — `remember` внутри ветки/без ключей: видимость пароля и результаты прошлого устройства «переезжают». → Ключи/`rememberSaveable`/сброс по deviceId. |
| U20 | P2 | `AtriHomeScreen.kt:124-191` — статус онлайн/офлайн считается в трёх местах разными строками и условиями; шапка и карточка расходятся. → Один источник статуса. |
| U21 | P2 | `CoverArt.kt:34-154` — загрузка и ошибка выглядят одинаково; bitmap декодируется в исходном размере; `LruCache(160)` считает записи, а не байты. → Разные состояния, downscale, кэш в байтах. |
| U22 | P2 | `MainActivity.kt:1237-3030` — шесть spring-переходов без reduced-motion и без predictive back. → Гейт по `motionDurationScale`, интеграция с back. |
| U23 | P2 | `Theme.kt:282-284` — в `MaterialTheme` только `colorScheme`, без `typography`/`shapes`; 146 ручных `fontSize`. → Задать типографику и формы в теме. |
| U24 | P2 | `Theme.kt:185-191` — нет `isSystemInDarkTheme()`/dynamic color и опции «как в системе». → Добавить режим follow-system. |
| U25 | P2 | Разъезжающиеся отступы (4/14/16/18dp) и размеры текста в карточках. → Токены `TypeUI.Space*`, единые паддинги. |

---

## 6. Разрез B — сборка, релиз, тесты, CI

| ID | Приоритет | Находка |
|---|---|---|
| B1 | P0 | `.github/workflows/release-app.yml:26-37` — Gradle 8.11 при требовании AGP ≥ 9.6.0; релиз не собирается. → См. P0-1. |
| B2 | P0 | `.github/workflows/release-app.yml:29-37,64` + `app/build.gradle.kts:28-32` — релиз = `assembleDebug`, `debuggable=true`, release не подписан, R8 выключен. → См. P0-2. |
| B3 | P0 | `app/atrios-signing.jks` + `.gitignore` — ключ и пароли в git, `*.jks` не игнорируется. → См. P0-2. |
| B4 | P1 | `app/build.gradle.kts:15-16` vs workflow:33-36 — три схемы версий: локально `2.9.2/20902`, CI `2.9.4/2090499`, артефакт уже 2.9.4; локальная сборка не установится поверх релиза. → Один `version.properties` и общая функция, проверка тега. |
| B5 | P1 | Нет CI на push/PR — тесты, lint и компиляция не являются гейтом. → `ci.yml`: `assembleDebug testDebugUnitTest lintDebug` + кэш и wrapper validation. |
| B6 | P1 | `AppUpdater.kt` — установка без подписи/хеша. → См. P0-3. |
| B7 | P2 | workflow:45-55 — бинарники runtime собираются из плавающего HEAD другой ветки/репозитория; два прогона одного тега дают разное. → Пин на SHA, публикация SHA-256. |
| B8 | P2 | `app/build.gradle.kts:29-31,44-52` — R8/resource shrink выключены, 58 МБ dex, почти весь `material-icons-extended`. → Включить R8 + shrink, заменить icons-extended на 58 используемых иконок. |
| B9 | P2 | `build.gradle.kts:1-9` — `buildscript` с KGP 2.5.0 поверх встроенного в AGP 9 Kotlin 2.2.10; версии в трёх местах, нет version catalog. → Убрать `buildscript`, добавить `libs.versions.toml` и `pluginManagement`. |
| B10 | P2 | `app/build.gradle.kts:34-37`, workflow:22-25 — нет `jvmToolchain(17)` и provisioning SDK 37.1 в CI; README обещает JDK 17, CI собирает на 21. → Toolchain + `setup-android`. |
| B11 | P2 | Тесты: 2 файла на ~13k строк, нет androidTest/UI/Robolectric/Kover; реальный `AndroidKeyStoreAeadBackend` не тестируется. → Instrumented-тест Keystore, Robolectric для клиентов, Compose-тесты, порог покрытия. |
| B12 | P2 | `README.md:47-54` — неверные ветка/SDK/AGP/Kotlin, нет раздела о релизе/подписи/тестах, нет `LICENSE`/`CHANGELOG`. → Переписать под фактический toolchain. |
| B13 | P2 | `AndroidManifest.xml:17-19` + backup XML — `allowBackup=false` делает правила no-op, но 14 строк исключений поддерживаются вручную. → Выбрать одну модель, генерировать исключения из констант. |
| B14 | P2 | `.gitignore`/индекс — не игнорируются `*.jks`, `*.keystore`, `keystore.properties`, `*.apk/aab`, `.kotlin/`, lint-results; `gradlew` с режимом 100644; нет `.gitattributes`. → Расширить ignore, `chmod +x`, добавить `.gitattributes`. |
| B15 | P2 | `gradle.properties:1-4` — нет caching/parallel/configuration-cache, heap 1 ГБ (lint занял 14 мин). → `-Xmx4g`, caching, parallel, configuration-cache, incremental. |
| B16 | P2 | Lint-отчёт — 14 UnusedResources: 15 `ic_ym_*` drawable не используются; `mipmap-anydpi-v26` избыточен при minSdk 26; гигантские vector path. → Удалить мёртвые ресурсы, поправить векторы, включить baseline. |
| B17 | P2 | workflow:7-12,21,67-70 — `workflow_dispatch` берёт тег, но checkout идёт с дефолтной ветки; нет `concurrency`; `gh release create || upload --clobber` скрывает ошибки; заметки релиза захардкожены; нет checksum. → `ref` из тега, concurrency, fail loudly, notes из коммитов, `.sha256`. |
| B18 | P2 | Нет baseline profile/Macrobenchmark и лимита размера APK; 741-КБ видео в `raw` для всех устройств. → Baseline profile, budget в CI, статичный fallback/меньший loop. |
| B19 | P2 | Монолитные файлы (262/73/66 КБ) в одном модуле — медленная компиляция/lint, конфликты. → Разнести по пакетам, позже `:core`/`:feature-*`, detekt-пороги. |
| B20 | P2 | Нет verification-metadata/locking и reproducible packaging. → `--write-verification-metadata sha256`, locking, фиксированные timestamps/порядок файлов, wrapper validation. |

---

## 7. План работ

**Этап 0 — стабилизация (0,5–1 день)**
Починить CI (P0-1), обновить README, свести версию в один источник, расширить `.gitignore`, `gradlew +x`, `.gitattributes`. Закоммитить.

**Этап 1 — безопасность релиза (1–2 дня)**
Ротация ключа, удаление `.jks` из git и истории, release signing из секретов, R8/shrink, `apksigner verify` в CI (P0-2, B2, B8). Проверка SHA-256 + подписи в `AppUpdater`, установка только по тапу (P0-3).

**Этап 2 — сохранность данных (1 день)**
`SpeakerStorage`/`VaultRepository` с `Result` и fail-closed, Keystore purge только на AEAD-ошибке, отображение реального результата записи (P0-5, A1–A4).

**Этап 3 — утечки секретов и OAuth (2–3 дня)**
Запрет токенов/PSK в relay, аутентифицированный handshake и pinning, secure RFCOMM, OAuth на code+PKCE с проверкой хоста и `state`, pinning для аккаунта/relay (P0-4, P0-6, S3–S7, S9).

**Этап 4 — архитектура (3–5 дней)**
ViewModel + `StateFlow` + `SavedStateHandle`, разбиение `MainActivity` на экраны, `ConnectionController`, `PlaybackReducer`/`VolumeController`/`PlaybackPoller`, `rememberSaveable` (A5–A9, U2).

**Этап 5 — UX и доступность (2–3 дня)**
Ripple/press-state, тач-таргеты 48dp, подтверждения удаления, семантика/TalkBack, типографика и font-scale, строки в ресурсы, адаптивные колонки, пауза шейдера/видео (U1–U10, U12).

**Этап 6 — качество (2–3 дня)**
CI-гейт, lint baseline, Robolectric/Compose/instrumented-тесты, Kover, baseline profile, бюджет размера APK, проверка зависимостей (B5, B11, B15–B20).

### Быстрые победы (день-два)

1. CI: убрать Gradle 8.11, звать `./gradlew` — 20 минут.
2. `assembleRelease` + R8 + подпись из секретов.
3. SHA-256 в апдейтере.
4. Подтверждения на 4 удаления + ripple + 48dp.
5. `rememberSaveable` для навигации и шитов.
6. Плюрализация «устройство/устройства/устройств» и сохранение комнаты.
7. README + единый источник версии.

---

## 8. Что уже зелёное

- `./gradlew :app:assembleDebug` — успешно.
- `./gradlew :app:testDebugUnitTest` — 11 тестов, 0 падений.
- `./gradlew :app:lintDebug` — 0 ошибок, 48 предупреждений.
- `./gradlew build --dry-run` — успешно.
- IDE Gradle Sync — успешно.
- APK установлен и запущен на эмуляторе (`Medium_Phone_API_37.0`), версия 2.9.4.
