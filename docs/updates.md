# Automatyczne aktualizacje (wyłączone)

Kod jest gotowy w `crates/updates`, ale żadna paczka go nie zawiera. Bez funkcji kompilacji `updates` program nie łączy się z siecią,
nie sprawdza wersji i nie ma o tym nic w interfejsie. Ten dokument opisuje, jak to działa i co trzeba zrobić, żeby włączyć.

## Jak to działa

1. Program pobiera `<adres>/alpha.json` i `<adres>/alpha.json.minisig`.
2. Sprawdza podpis [minisign](https://jedisct1.github.io/minisign/) (Ed25519) kluczem publicznym wbudowanym podczas kompilacji.
   Bez dobrego podpisu nie czyta z pliku niczego.
3. Porównuje wersje według SemVer: `alpha.9` < `alpha.10` < `beta.1` < `rc.1` < wersja bez dopisku. Bierze tylko nowszą.
   Najnowszą wersję, jaką mu pokazano, zapisuje w `updates/newest.txt`. Starszy manifest, nawet z dobrym podpisem, odrzuca,
   więc nikt nie cofnie programu do wersji ze znanym błędem.
4. Pobiera instalator do pliku `.part` w `%LOCALAPPDATA%\MedalCraft\MedalCraft\data\updates`. Przerywa, gdy plik jest dłuższy niż w manifeście,
   a potem porównuje rozmiar i SHA-256. Zły plik od razu znika.
5. Czeka na zwykłe zakończenie programu. Nic nie dzieje się w trakcie nagrywania ani zapisu: instalator rusza dopiero po zamknięciu silnika,
   gdy wszystkie pliki są zapisane.
6. Tuż przed startem sprawdza sumę jeszcze raz i trzyma plik otwarty tak, że nikt go nie podmieni. Uruchamia go
   z `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER`. Dopisek `/startagain=1` włącza po aktualizacji nową wersję w tle.

| Skąd jest program | Co robi moduł |
| --- | --- |
| Instalator Windows (obok jest `unins000.exe`) | Pobiera i instaluje |
| Wersja przenośna, AppImage | Nic. Może kiedyś powiedzieć, że jest nowa wersja; pliki podmienia użytkownik (`Way::ByHand`) |
| Flatpak, paczka dystrybucji, własna kompilacja | Nic i nigdy nie pyta sieci: aktualizuje sklep lub system (`Way::Store`) |

## Manifest

```json
{
  "format": 1,
  "channel": "alpha",
  "version": "0.1.0-alpha.7",
  "packages": [
    {
      "target": "windows-x86_64-setup",
      "url": "https://github.com/AvelDev/MedalCraft/releases/download/v0.1.0-alpha.7/MedalCraft-0.1.0-alpha.7-setup.exe",
      "size": 61234567,
      "sha256": "…"
    }
  ]
}
```

Kanał `alpha` przyjmuje każdą wersję, `beta` wersje `beta`, `rc` i gotowe, `stable` tylko gotowe. Nieznane klucze są dozwolone.
Zmiana znaczenia istniejących wymaga nowego `format`: starsze programy odrzucą taki plik i trzeba je będzie zaktualizować ręcznie.

## Co zrobić, żeby włączyć

1. **Klucz.** Na komputerze właściciela, najlepiej bez sieci: `minisign -G -p medalcraft.pub -s medalcraft.key`. Klucz prywatny ma hasło
   i nie trafia do repozytorium, na serwer ani do GitHub Actions. Zrób kopię w innym miejscu: bez klucza nie da się już wydać aktualizacji
   dla zainstalowanych programów, a kto go ma, może zainstalować na nich cokolwiek.
2. **Adres.** Stały adres `https://`, pod którym będą `alpha.json` i `alpha.json.minisig`, na przykład GitHub Pages. Adres „najnowszego wydania” GitHuba
   pomija wersje próbne, więc się nie nadaje.
3. **Zgoda i interfejs.** To jeszcze nie istnieje i musi powstać przed włączeniem:
   - ustawienie „Aktualizuj sam” (`config/default.toml`, `Settings`, `disclosure.rs`) i pytanie o zgodę, bo program zapewnia dziś, że sam niczego nie wysyła;
   - wiadomość „Nowa wersja zainstaluje się po zamknięciu” z przyciskiem do listy zmian, a dla wersji przenośnej i AppImage sama informacja;
   - opcjonalnie przycisk „Zainstaluj teraz”: aktywny tylko, gdy `Work::may_end()`, i z `start(true)`;
   - dopisek w `docs/install-windows.md`, z czym program się łączy.
   Miejsce na to jest w `apps/desktop/src/gui/updates.rs`.
4. **Kompilacja.** W `scripts/package.ps1` ustaw `MEDALCRAFT_UPDATE_KEY` (drugi wiersz pliku `.pub`) i `MEDALCRAFT_UPDATE_MANIFEST` (adres `alpha.json`),
   a do `--features gui` dopisz `updates`. Bez tych dwóch zmiennych nawet program z funkcją `updates` nikogo nie pyta.
5. **Każde wydanie.** Najpierw opublikuj instalator, potem opisz go i podpisz, a manifest z podpisem wgraj na końcu:

   ```powershell
   pwsh scripts/update-manifest.ps1 -Setup dist/<wersja>/MedalCraft-<wersja>-setup.exe -Url <adres pliku w wydaniu> -Out dist/updates
   minisign -S -s medalcraft.key -m dist/updates/alpha.json
   minisign -V -p medalcraft.pub -m dist/updates/alpha.json
   ```
6. **Próba na osobnym komputerze lub maszynie wirtualnej:** z wersji N do N+1, także podczas nagrywania, bez sieci, z uszkodzonym plikiem i ze starym manifestem.

## O czym pamiętać

- Wycofanie wydania: nie wracaj do starszego numeru, wydaj nowszy. Program, który widział wersję wycofaną, starszej już nie przyjmie.
- Kto przejmie serwer, może tylko zataić nowe wersje, pokazując stary manifest. Nie podsunie własnego pliku. Program nie wykryje takiego zatajenia.
- Zmiana klucza: najpierw wydanie podpisane starym kluczem, które ma już wbudowany nowy.
- Instalator nie ma podpisu Authenticode. SmartScreen nie pyta przy pliku pobranym przez program, ale Inteligentna kontrola aplikacji może go zablokować.
- Wersja N+1 instaluje się bez pytań, więc nie może wymagać uprawnień administratora ani nowszego Windows niż N.

## Testy

`cargo test -p medalcraft-updates` działa na lokalnych danych, bez sieci: podpis (publiczny przykład z dokumentacji `minisign-verify`, więc w repozytorium nie ma żadnego klucza prywatnego),
manifest, porównania wersji, cofanie, pobieranie i podmiana pliku. Prawdziwego instalatora żaden test nie uruchamia.
Kompilację z interfejsem sprawdza `cargo check -p medalcraft-desktop --features updates`.
