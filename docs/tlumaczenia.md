# Tłumaczenia

**Od alpha.7 na razie tylko angielski i polski.** Nowych tekstów nie tłumaczymy na inne języki: pokazują się tam po angielsku. Wrócimy do nich później.

Angielski jest językiem źródłowym i domyślnym. Polski jest pełny (1391 tekstów). Pozostałe języki mają najważniejsze teksty (834, w tym całą listę zmian i wszystko, co doszło w alpha.6), a reszta pokazuje się po angielsku.
Jak dodać tekst albo język: [development.md](development.md#teksty-i-języki).

## Zasady

- Tłumacz znaczenie, nie słowa. Najpierw słownik poniżej, potem reszta.
- „MedalCraft”, „FFmpeg”, „GIF”, nazwy klawiszy i kodeków zostają bez zmian, także „Ctrl” po niemiecku i „Esc” po francusku: tak samo pokazuje je pole skrótu.
- Parametry (`{}`, `{game}`) muszą być te same co w źródle, kolejność może być inna.
- „Long recording” to nagranie włączane i wyłączane ręcznie, w odróżnieniu od klipu. „Crop” to kadr, a „Shorten” to skrócenie w czasie: to dwa różne słowa.
- „Press” i „Hold” przy skrócie to naciśnięcie i przytrzymanie. Zdanie o skrócie ma dwie wersje; „Hold” musi brzmieć tak samo na przycisku i w cytacie.
- „Quick settings over the game” to panel ze skrótu, a „Overlay” to krótkie komunikaty nad grą.
- „Overwrite” to nadpisanie oryginału w edytorze; w języku bez dobrego czasownika może być „zastąp”.
- „Buffer” na górnym pasku to długość, jaką program trzyma w pamięci. W ustawieniach nie ma tego słowa: jest „Keep in memory”.
- `{time}` to gotowa długość ze skrótami („1 min 30 s”), więc zdanie musi pasować do każdej liczby i nie może doklejać do niej końcówek.
- Tekst na przycisku ma być krótki: miejsca jest niewiele więcej niż po angielsku.

## Słownik

| Język | Zwrot | Klip | Nagrywanie | Bufor | Nakładka | Zrzut ekranu | Skrót | Znacznik | Kosz | Zasobnik |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| English (US) | you | clip | recording | replay buffer | overlay | screenshot | hotkey | marker | trash | tray |
| Polski | ty | klip | nagrywanie | bufor | nakładka | zrzut ekranu | skrót | znacznik | kosz | zasobnik |
| Deutsch | du | Clip | Aufnahme | Replay-Puffer | Overlay | Screenshot | Tastenkombination | Markierung | Papierkorb | Infobereich |
| Français (FR) | vous | clip | enregistrement | tampon de relecture | overlay | capture d’écran | raccourci | repère | corbeille | zone de notification |
| Español (ES) | tú | clip | grabación | búfer de repetición | interfaz superpuesta | captura de pantalla | atajo | marcador | papelera | bandeja del sistema |
| Italiano | tu | clip (r. ż.) | registrazione | buffer di replay | overlay | screenshot | scorciatoia | marcatore | cestino | area di notifica |
| Nederlands | je | clip | opname | replaybuffer | overlay | screenshot | sneltoets | markering | prullenbak | systeemvak |
| Português (BR) | você | clipe | gravação | buffer de repetição | sobreposição | captura de tela | atalho | marcador | lixeira | bandeja do sistema |
| Limba Română | tu | clip | înregistrare | buffer de reluări | interfață suprapusă | captură de ecran | scurtătură | marcaj | coș de gunoi | bara de sistem |
| Русский | вы | клип | запись | буфер повтора | оверлей | снимок экрана | сочетание клавиш | метка | корзина | область уведомлений |
| български | вие | клип | запис | буфер за повторение | наслагване | екранна снимка | клавишна комбинация | маркер | кошче | системна област |
| Ελληνικά | εσείς | κλιπ | καταγραφή | προσωρινή μνήμη επανάληψης | επικάλυψη | στιγμιότυπο οθόνης | συντόμευση | δείκτης | κάδος | περιοχή ειδοποιήσεων |
| Türkçe | siz | klip | kayıt | tekrar oynatma arabelleği | oyun içi arayüz | ekran görüntüsü | kısayol | işaret | çöp kutusu | sistem tepsisi |
| Tiếng Việt | bạn | clip | ghi hình | bộ đệm phát lại | lớp phủ | ảnh chụp màn hình | phím tắt | đánh dấu | thùng rác | khay hệ thống |
| Bahasa Indonesia | Anda | klip | perekaman | buffer replay | overlay | tangkapan layar | pintasan | penanda | sampah | baki sistem |
| Wikang Tagalog | ikaw (mo) | clip | pag-record | replay buffer | overlay | screenshot | shortcut | marker | basurahan | system tray |
| ภาษาไทย | คุณ | คลิป | การบันทึก | รีเพลย์บัฟเฟอร์ | โอเวอร์เลย์ | ภาพหน้าจอ | ปุ่มลัด | เครื่องหมาย | ถังขยะ | ถาดระบบ |
| 日本語 | です・ます | クリップ | 録画 | リプレイバッファ | オーバーレイ | スクリーンショット | ショートカット | マーカー | ゴミ箱 | システムトレイ |
| 한국어 | 합니다 / 하세요 | 클립 | 녹화 | 리플레이 버퍼 | 오버레이 | 스크린샷 | 단축키 | 마커 | 휴지통 | 시스템 트레이 |
| 简体中文 | 你 | 剪辑 | 录制 | 回放缓存 | 叠加界面 | 屏幕截图 | 快捷键 | 标记 | 回收站 | 系统托盘 |
| 繁體中文 | 你 | 剪輯 | 錄製 | 重播緩衝 | 內嵌介面 | 螢幕擷取畫面 | 快速鍵 | 標記 | 垃圾桶 | 系統匣 |
| العربية | rzeczowniki odsłowne, tryb rozkazujący | مقطع | تسجيل | المخزن المؤقت لإعادة العرض | الواجهة فوق اللعبة | لقطة شاشة | اختصار | علامة | المهملات | منطقة الإشعارات |

## Źródła

Wzięte są z nich tylko nazwy rzeczy, nie zdania.

- Nagrywanie, bufor, zrzut, kadr, wyciszenie, zasobnik: [pliki językowe OBS Studio](https://github.com/obsproject/obs-studio/tree/master/frontend/data/locale).
- Klip, znacznik: [nagrywanie gier na Steamie](https://store.steampowered.com/gamerecording) (`?l=german`, `?l=japanese` itd.).
- Nakładka: [Steamworks, Steam Overlay](https://partner.steamgames.com/doc/features/overlay) (`?l=…`) i [pomoc Discorda](https://support.discord.com/hc/articles/217659737).
- Skrót, zrzut ekranu: [skróty klawiaturowe w Windows](https://support.microsoft.com/windows/keyboard-shortcuts-in-windows-dcc61a57-8ff0-cffe-9796-cb9706c75eec) w danym języku.
- Kosz: [pomoc Dysku Google](https://support.google.com/drive/answer/2375102) (`?hl=…`).
- Pojęcia z nagrywania klipów po angielsku: [pomoc Medal.tv](https://support.medal.tv/).

## Czego nie jesteśmy pewni

Tłumaczenia nie były czytane przez osoby, dla których to język ojczysty. Kolejność, w jakiej warto je pokazać komuś takiemu:

| Język | Co sprawdzić |
| --- | --- |
| Wikang Tagalog | Całość. Brak dobrych źródeł, więc sporo słów zostało po angielsku; „basurahan” na kosz to nasz wybór. |
| العربية | Nazwa nakładki (Steam i Discord mają te strony po angielsku), liczebniki, zdania z angielską nazwą w środku. |
| ภาษาไทย | Nazwy ustawień, odstępy między zdaniami bez kropek. |
| български | Nazwa nakładki i kosza, formy grzecznościowe. |
| Ελληνικά | „επικάλυψη” na nakładkę, „καταγραφή” wobec „εγγραφή”, dopełniacz po skrótach. |
| Tiếng Việt, Bahasa Indonesia, Türkçe, Limba Română | Długie objaśnienia w ustawieniach i pierwsze kroki. |
| 한국어, 日本語, 繁體中文, 简体中文 | Naturalność objaśnień; „długie nagranie” nie ma tam utartej nazwy. |
| Deutsch, Français, Español, Italiano, Nederlands, Português, Русский | Najmniejsze ryzyko; wystarczy rzut oka. |
