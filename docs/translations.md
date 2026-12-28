# Translations

All 22 languages are kept up to date with new texts. Older texts that are still missing in a language show in English.

English is the source and default language. Polish is complete.
New texts are translated with `scripts/translate.py`, which uses the `agy` command and the rules below.
How to add a text or a language: [development.md](development.md#texts-and-languages).

## Rules

- Translate the meaning, not the words. First the glossary below, then the rest.
- "MedalCraft", "FFmpeg", "GIF" and the names of keys and codecs stay unchanged, also "Ctrl" in German and "Esc" in French: the hotkey field shows them the same way.
- Parameters (`{}`, `{game}`) must be the same as in the source; the order may differ.
- "Long recording" is a recording turned on and off by hand, as opposed to a clip. "Crop" is about the picture frame, and "Shorten" is about time: these are two different words.
- "Tap" and "Long press" of a hotkey are pressing and holding it; the words are the same as in Medal.tv.
- "Quick settings over the game" is the panel opened with a hotkey, and "Overlay" is the short messages over the game.
- "Overwrite" is overwriting the original in the editor; in a language without a good verb it can be "replace".
- "Buffer" on the top bar is the length that the program keeps in memory. The settings do not use this word: they say "Keep in memory".
- `{time}` is a finished length with abbreviations ("1 min 30 s"), so the sentence must fit every number and must not attach endings to it.
- Text on a button must be short: there is little more space than in English.

## Glossary

| Language | Form of address | Clip | Recording | Buffer | Overlay | Screenshot | Hotkey | Marker | Trash | Tray |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| English (US) | you | clip | recording | replay buffer | overlay | screenshot | hotkey | marker | trash | tray |
| Polski | ty | klip | nagrywanie | bufor | nakładka | zrzut ekranu | skrót | znacznik | kosz | zasobnik |
| Deutsch | du | Clip | Aufnahme | Replay-Puffer | Overlay | Screenshot | Tastenkombination | Markierung | Papierkorb | Infobereich |
| Français (FR) | vous | clip | enregistrement | tampon de relecture | overlay | capture d’écran | raccourci | repère | corbeille | zone de notification |
| Español (ES) | tú | clip | grabación | búfer de repetición | interfaz superpuesta | captura de pantalla | atajo | marcador | papelera | bandeja del sistema |
| Italiano | tu | clip (feminine) | registrazione | buffer di replay | overlay | screenshot | scorciatoia | marcatore | cestino | area di notifica |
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
| العربية | verbal nouns, imperative | مقطع | تسجيل | المخزن المؤقت لإعادة العرض | الواجهة فوق اللعبة | لقطة شاشة | اختصار | علامة | المهملات | منطقة الإشعارات |

## Sources

Only the names of things are taken from them, not sentences.

- Recording, buffer, screenshot, crop, mute, tray: [OBS Studio language files](https://github.com/obsproject/obs-studio/tree/master/frontend/data/locale).
- Clip, marker: [game recording on Steam](https://store.steampowered.com/gamerecording) (`?l=german`, `?l=japanese` and so on).
- Overlay: [Steamworks, Steam Overlay](https://partner.steamgames.com/doc/features/overlay) (`?l=…`) and [Discord help](https://support.discord.com/hc/articles/217659737).
- Hotkey, screenshot: [keyboard shortcuts in Windows](https://support.microsoft.com/windows/keyboard-shortcuts-in-windows-dcc61a57-8ff0-cffe-9796-cb9706c75eec) in the given language.
- Trash: [Google Drive help](https://support.google.com/drive/answer/2375102) (`?hl=…`).
- Clip recording terms in English: [Medal.tv help](https://support.medal.tv/).

## What we are not sure about

The translations have not been read by native speakers. The order in which it is worth showing them to one:

| Language | What to check |
| --- | --- |
| Wikang Tagalog | Everything. There are no good sources, so many words stayed in English; "basurahan" for the trash is our choice. |
| العربية | The name of the overlay (Steam and Discord have these pages in English), numerals, sentences with an English name inside. |
| ภาษาไทย | Names of settings, spaces between sentences without periods. |
| български | The names of the overlay and trash, polite forms. |
| Ελληνικά | "επικάλυψη" for the overlay, "καταγραφή" versus "εγγραφή", the genitive after abbreviations. |
| Tiếng Việt, Bahasa Indonesia, Türkçe, Limba Română | Long explanations in the settings and the first steps. |
| 한국어, 日本語, 繁體中文, 简体中文 | Whether the explanations sound natural; "long recording" has no established name there. |
| Deutsch, Français, Español, Italiano, Nederlands, Português, Русский | The smallest risk; a quick look is enough. |
