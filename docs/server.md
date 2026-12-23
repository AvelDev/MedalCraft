# Serwer społeczności: projekt

Stan: **zaakceptowany przez użytkownika 23.12.2026**. Co jest już zbudowane, mówią wyniki tasków w [06-spolecznosc.md](tasks/06-spolecznosc.md).
Liczby i źródła sprawdzono 23.12.2026; [lista źródeł](#źródła) jest na końcu, a w tekście są numery, np. [1].

## Na początek

**Rekomendacja.** Konta, opisy klipów, komentarze i miniatury trzymamy w Appwrite. Film zostaje na Google Drive autora, który
aplikacja już obsługuje. Link do klipu prowadzi na stronę MedalCraft z odtwarzaczem Google. Kosztuje to 0 zł i wystarcza dla około
300 aktywnych osób; na start limit 150 kont i zaproszenia. Testujemy na Appwrite w Dockerze, potem przechodzimy na Appwrite Cloud.

**Najważniejsze ograniczenie.** Filmy nie zmieszczą się w darmowym Appwrite Cloud. 5 GB transferu miesięcznie [1] to około
333 odtworzenia klipu 15 MB, łącznie dla wszystkich. Przy naszych założeniach kończy się to przy **7 aktywnych osobach**.
Po przekroczeniu Appwrite odcina całe API [2], więc przestają działać także konta i komentarze.

Z tego wynika druga zła wiadomość: **link wklejony na Discordzie pokaże obraz i tytuł, ale nie odtwarzacz**. Discord wymaga adresu
samego pliku wideo [3], a Google Drive go w tej roli nie zapewnia. Film w samym Discordzie nadal daje istniejące „Kopiuj plik”.

### Decyzje

Podjął je użytkownik 23.12.2026. Otwarte zostają punkty 4 i 7 oraz wszystko, co ma znak ⚖.

| # | Pytanie | Decyzja |
| --- | --- | --- |
| 1 | Który wariant? | Hybryda: Appwrite i Google Drive autora |
| 2 | Czy wystarczy karta z obrazem na Discordzie, a odtwarzacz dopiero na stronie klipu? | Tak. Odtwarzacz w Discordzie wymagałby płatnego miejsca na pliki albo darmowego planu Pro dla projektów open source ([niżej](#co-zrobić-gdy-zabraknie-miejsca)) |
| 3 | Miesięczny limit kosztów? | 0 zł, bez podawania karty. Do 150 kont, na zaproszenia |
| 4 | Kto zagląda do konsoli Appwrite co najmniej raz w tygodniu? Bez tego projekt jest wstrzymywany po 7 dniach, a po 90 kolejnych usuwany [4][5] | **Otwarte.** Użytkownik chce, żeby robił to Claude; sposób nie jest ustalony ([niżej](#otwarte-przed-przejściem-na-cloud)) |
| 5 | Czym się logować? | Tylko Discord. Trzeba założyć aplikację w panelu Discorda |
| 6 | Od jakiego wieku? | 16 lat, do potwierdzenia przez prawnika ⚖ |
| 7 | Kto figuruje jako administrator danych i kontakt do zgłoszeń? | **Otwarte.** Zalecenie: właściciel, z osobnym adresem e-mail tylko do tego celu |
| 8 | Kiedy wpuścić obce osoby? | Dopiero po tasku 6.6 i rozmowie z prawnikiem. Wcześniej tylko znajomi z zaproszeniem |
| 9 | Gdzie trzymać kod serwera? | W tym repo, w folderze `server/` |

Użytkownik zgodził się też na testowy Appwrite w Dockerze na swoim komputerze: około 20 GB, dostęp do gniazda Dockera, tylko `localhost`.

### Otwarte przed przejściem na Cloud

**Cotygodniowa wizyta w konsoli.** Ma ją robić Claude, ale to wymaga dwóch rzeczy, których nie ma: zaplanowanego zadania i dostępu do konta Appwrite
użytkownika. Nic z tego nie jest zautomatyzowane. Do rozstrzygnięcia: czy oddać komuś lub czemuś dostęp do konta właściciela i jak go ograniczyć,
czy taka wizyta w ogóle liczy się jako aktywność i nie jest obchodzeniem usypiania, którego nie chcemy ([część 2](#limity-darmowego-planu-appwrite-cloud)),
i kto reaguje, gdy zadanie się nie wykona. Bez odpowiedzi nie przechodzimy na Cloud. Lokalnego serwera to nie dotyczy.

## 1. Porównanie wariantów

| | A. Wszystko w Appwrite Cloud Free | B. Własny Appwrite na komputerze | C. Same linki Google Drive | D. Hybryda (zalecana) |
| --- | --- | --- | --- | --- |
| Koszt | 0 zł, ale do ok. 7 osób | Prąd, stałe łącze, zwykle domena | 0 zł | 0 zł do ok. 300 osób |
| Konta, feed, komentarze | Tak | Tak | Nie | Tak |
| Discord | Odtwarzacz | Odtwarzacz, gdy komputer jest włączony | Zwykła karta Google | Obraz i tytuł klipu; odtwarzacz na stronie |
| Kto widzi klip | Pilnuje serwer | Pilnuje serwer | Każdy z linkiem | Stronę pilnuje serwer, plik na Drive widzi każdy, kto zna jego adres |
| Cofnięcie publikacji | Od razu, usuwamy plik | Od razu, usuwamy plik | Autor wyłącza udostępnianie | Strona znika od razu, a aplikacja autora wyłącza udostępnianie na Drive |
| Praca | Mało | Aktualizacje, kopie, bezpieczeństwo, komputer włączony całą dobę | Gotowe | Limity i cotygodniowa wizyta w konsoli |
| Główne ryzyko | Jeden popularny klip wyłącza wszystko | Domowy adres IP jest publiczny, awaria domowego łącza wyłącza serwis | Brak moderacji i społeczności | Zależność od dwóch dostawców |

**Wariant B zostaje tylko do testów.** Producent sam pisze, że własny serwer często kosztuje więcej, gdy doliczyć czas [6].

### Co trzeba wiedzieć o Google Drive

- **Osadzanie.** Na stronie da się wstawić podgląd Drive (`/preview`). To powszechna praktyka, ale nie znalazłem oficjalnej gwarancji
  od Google: *niepotwierdzone*, do sprawdzenia przed budową 6.3.
- **Bezpośredni plik.** API daje `webContentLink`, czyli link do pobierania w przeglądarce [7]. Nie jest opisany jako adres do odtwarzania
  na innych stronach. Nie traktujemy go jako źródła dla Discorda.
- **Limity.** Google pisze o limicie odtworzeń dla osób niezalogowanych i o czasie przetwarzania po wysłaniu [8], ale nie podaje liczb.
  Popularny klip może więc na jakiś czas przestać działać.
- **Miejsce.** Darmowe konto ma 15 GB, wspólne z Gmailem i Zdjęciami [9]. To około 250 klipów po 60 MB.
- **Uprawnienia.** Zakres `drive.file` obejmuje tylko pliki tej aplikacji i nie jest wrażliwy [10], więc pełna weryfikacja nie jest
  obowiązkowa [11]. Projekt Google trzeba jednak przełączyć z „Testing” na „In production”: tryb testowy ma limit 100 osób [12],
  a dostęp do Drive wygasa w nim po 7 dniach [13].
- **Prywatność autora.** Google może pokazać oglądającym nazwę konta autora. *Niepotwierdzone*; sprawdzić na koncie testowym
  i ostrzec przed pierwszą publikacją.
- **Koszt API.** Zwykły poziom pozostaje bezpłatny także po zmianach z 1.04.2027 i nie wystawia rachunków [14].

### Co trzeba wiedzieć o Discordzie

- Potrzebny jest `og:video` ze ścieżką do pliku `.mp4`, `.webm` lub `.mov` po HTTPS oraz `og:image`. Discord nie wykonuje JavaScriptu,
  a pobranie strony razem ze zmierzeniem filmu musi się zmieścić w 10 s. Strona może mieć do 50 MB danych [3].
- Limit rozmiaru samego filmu nie jest podany. Liczba 100 MB krąży po forach: *niepotwierdzone*.
- Discord pobiera plik z naszego serwera, więc ten transfer obciąża nas. Potem może podawać film przez własny serwer pośredni
  (pole `proxy_url` [15]). Jak długo trzyma kopię: *niepotwierdzone*. W rachunkach liczę każde odtworzenie jako pełny plik.
- Karta jest pamiętana około 30 minut [3]. Cofnięty klip może więc jeszcze chwilę mieć obraz w rozmowie, a kopii w Discordzie nie usuniemy.

## 2. Miejsce i transfer

### Limity darmowego planu Appwrite Cloud

| Co | Limit | Po przekroczeniu |
| --- | --- | --- |
| Transfer | 5 GB na miesiąc [1] | API odmawia dostępu do końca okresu [2] |
| Miejsce | 2 GB [1] | Koniec wysyłania plików, aż coś usuniemy [2] |
| Jeden plik | 50 MB [1] | Plik odrzucony |
| Aktywni użytkownicy | 75 000 na miesiąc [1] | Koniec nowych kont [2] |
| Odczyty / zapisy bazy | 500 000 / 250 000 na miesiąc [1] | Ograniczanie zapytań [16] |
| Wykonania funkcji | 750 000 i 100 GB-godzin na miesiąc [1] | Funkcje wyłączone [2] |
| Realtime | 250 połączeń naraz, 2 mln wiadomości [1] | Realtime wyłączony [2] |
| Projekty | 2, ze wspólnymi limitami [1] | – |
| W projekcie | 1 baza, 1 bucket, 2 funkcje, strony bez limitu [1] | – |
| Zadania cykliczne | nie częściej niż co 60 minut [1] | – |
| Kopie zapasowe, własny SMTP, przekształcanie obrazów | brak [1] | – |
| Własna domena | 1 na organizację, sama domena płatna [1] | – |

- Limity są wspólne dla obu projektów, więc drugi projekt nic nie daje. Dokumentacja Appwrite w jednym miejscu podaje jeszcze 3 buckety
  i 5 funkcji [2]; przyjmuję surowszy cennik.
- Jeden odczyt to jeden wiersz, a nie jedno zapytanie. Lista 20 klipów to 20 odczytów [16].
- „Aktywność”, która chroni przed uśpieniem, to praca w konsoli [4]. Z opisu wynika, że sam ruch użytkowników nie wystarcza.
  Nie zamierzamy tego obchodzić automatem.

### Założenia

Nie mamy prawdziwych użytkowników, więc to szacunki. „Osoba” to ktoś aktywny w danym miesiącu. 1 GB = 1000 MB.

| Założenie na osobę i miesiąc | Wartość |
| --- | --- |
| Opublikowane klipy | 4 |
| Wyświetlenia jednego klipu | 10, plus jedno pobranie karty przez Discorda |
| Klip do sieci | 30 s przy 4 Mb/s, czyli 15 MB |
| Obraz klipu, miniatura, strona, awatar | 40 KB, 15 KB, 10 KB, 10 KB |
| Otwarcia społeczności | 15, za każdym razem 2 strony feedu po 20 klipów i 30 innych wierszy |
| Powtórne pobrania | z pamięci aplikacji 40% miniatur i 80% awatarów |
| Przechowywanie | hybryda: 12 miesięcy; filmy w Appwrite: 1 miesiąc |
| Status „w grze” | włącza 30% osób, 40 godzin gry, sygnał co 10 minut |
| Lista znajomych | 10 osób, otwierana przy każdym wejściu do społeczności; mieści się w „30 innych wierszach” |

```text
filmy, transfer  = klipy × rozmiar × (1 wysłanie + 1 Discord + 10 wyświetleń) = 4 × 15 MB × 12 = 720 MB
filmy, miejsce   = klipy × rozmiar × miesiące                                = 4 × 15 MB × 1  =  60 MB
hybryda, transfer = obrazy przy wysłaniu 0,22 + karty Discorda 0,20 + strony klipów 2,00
                    + miniatury 5,40 + awatary 0,60 + dane 0,63              =   9,05 MB
hybryda, miejsce = 4 × 12 × 55 KB + 30 KB awatara                            =   2,67 MB
odczyty bazy     = 15 × (40 + 30) + 40 stron klipów × 12 + 60 przy zapisach
                    + status 0,3 × 240                                       =  1662
zapisy bazy      = 112 + status 0,3 × 240 + liczniki listy 15 + ich sprzątanie 15
                    + pierwszy i ostatni sygnał 12                           =   226
wykonania        = 15 × 5 + 4 + 30 + 40 stron klipów + 72 status             =   221
liczba osób      = limit planu / zużycie na osobę
```

### Wynik

| Na miesiąc | 100 osób | 1000 osób | 10 000 osób | Free wystarcza dla |
| --- | --- | --- | --- | --- |
| **Filmy w Appwrite:** transfer | 72,9 GB | 729 GB | 7,29 TB | **6 osób** |
| miejsce | 6,0 GB | 60 GB | 603 GB | 33 osób |
| **Hybryda:** odczyty bazy | 166 tys. | 1,66 mln | 16,6 mln | **300 osób** |
| transfer | 0,9 GB | 9,1 GB | 90,5 GB | 552 osób |
| miejsce po roku | 0,27 GB | 2,7 GB | 26,7 GB | 749 osób |
| zapisy bazy | 23 tys. | 226 tys. | 2,26 mln | 1106 osób |
| wykonania | 22 tys. | 221 tys. | 2,21 mln | 3393 osób |

- **Darmowy plan kończy się przy 7. osobie z filmami i około 300. osobie w hybrydzie.** Pierwsze kończą się odczyty bazy, nie transfer.
- Gdy ludzie są dwa razy aktywniejsi, hybryda kończy się przy 150 osobach, a przy połowie aktywności przy 601. Stąd limit 150 kont.
- **100 osób się zmieści, 1000 i 10 000 nie.**
- Domyślne nagranie MedalCraft (16 Mb/s) ma 60 MB na 30 s, więc nie przeszłoby nawet limitu 50 MB na plik. Do 50 MB wchodzi około 25 s.
- Jedyny przypadek, w którym filmy mieszczą się w Free, to wąska grupa kilku osób.

**Zmierzone w 6.5** na lokalnym Appwrite. Odczyt to każdy zwrócony wiersz i każda pusta lista, zapis to każda zmiana w transakcji.

| Operacja | Odczyty | Zapisy |
| --- | --- | --- |
| Lista 10 znajomych, nikt nie jest online / troje online | 22 / 24 | 1 |
| Zaproszenie (rośnie z liczbą znajomych, tu 10) | 13 | 2 |
| Przyjęcie zaproszenia (jak wyżej) | 16 | 3 |
| Cofnięcie zaproszenia | 2 | 3 |
| Zablokowanie | 3 | 3 |
| Status: pierwszy sygnał / kolejny / wyłączenie | 1 / 1 / 0 | 2 / 1 / 1 |

Pierwszy szacunek nie liczył odczytu przy każdym sygnale statusu, liczników listy ani ich sprzątania. Dlatego odczyty wzrosły z 1590 do 1662, a zapisy ze 184 do 226.

### Limity i zachowanie aplikacji

| Limit | Wartość | Po co |
| --- | --- | --- |
| Konta | 150 | Zapas na dwukrotnie większą aktywność |
| Publikacje | 20 miesięcznie i 100 widocznych naraz na konto | Przy 150 kontach obrazy zajmą ok. 0,83 GB, a w najgorszym razie 1,6 GB z 2 GB |
| Klip | do 5 minut i 500 MB na Drive autora | Szybkie wysyłanie |
| Obraz i miniatura | 80 KB i 25 KB | Transfer |
| Komentarze i polubienia | 30 i 200 dziennie na konto | Odczyty, spam |
| Znajomi | 50 znajomych, 20 zaproszeń wysłanych i 50 otrzymanych naraz | Odczyty, spam |
| Zapytania o znajomych | dziennie 200 list, 30 zaproszeń, 100 zmian; status najwyżej co 30 s | Zgadywanie nicków, spam |

Funkcja serwerowa będzie prowadzić własny licznik miesięczny (od 6.3), bo limitu nie wolno przekroczyć po cichu:

1. **Od 80%** nie ma nowych kont i publikacji. Aplikacja mówi: „Społeczność osiągnęła miesięczny limit. Publikowanie wróci w następnym okresie”.
2. **Od 95%** feed pokazuje ostatnią zapisaną listę, a status „w grze” się wyłącza.
3. **Po odcięciu przez Appwrite** aplikacja pokazuje „Społeczność jest niedostępna”. Biblioteka, nagrywanie, „Kopiuj plik” i linki
   do Google Drive działają dalej. Czekające publikacje zostają w kolejce i nie są ponawiane w pętli.

### Co zrobić, gdy zabraknie miejsca

| Droga | Koszt | Uwagi |
| --- | --- | --- |
| Program Appwrite dla open source | 0 zł | Plan Pro za darmo. Wymaga m.in. 100 gwiazdek i 15 kontrybucji na GitHubie; decyzja należy do Appwrite [17] |
| Plan Pro | od 25 USD miesięcznie [1] | Hybryda dla 1000 osób: ok. 25 USD, dla 10 000: ok. 35 USD. Z filmami dla 10 000: ok. 841 USD |
| Filmy w Cloudflare R2 | 10 GB za darmo, transfer za 0 zł [18] | Daje odtwarzacz w Discordzie. Wymaga aktywowania subskrypcji [19] i własnej domeny [20], a nadwyżka kosztuje, więc nie spełnia dziś warunku 0 zł |

Kwoty policzone z cennika [1], bez podatków. Plan Pro mieści 2 TB transferu i 150 GB [1], więc po przyjęciu do programu można wrócić do odtwarzacza w Discordzie.

## 3. Budowa

```text
Aplikacja ──(sesja)──► funkcja „api” ──► baza i obrazy w Appwrite
    │                                          ▲
    └──(token Google)──► Drive autora          │
                              ▲                │
Przeglądarka, Discord ──► strona „www” ────────┘   (odtwarzacz Drive dopiero po kliknięciu)
```

- **Strona klipu** działa w Appwrite Sites z renderowaniem po stronie serwera, bo Discord czyta tylko gotowy HTML. Adres na start
  to darmowa domena `*.appwrite.network` [21].
- **Dwie funkcje**, bo tyle daje plan: `api` obsługuje wszystkie zapytania, `jobs` co godzinę sprząta. Obie i strona w TypeScript,
  jednym języku dla całego serwera.
- **Repo.** Folder `server/` obok aplikacji, poza workspace Cargo. Zmiana API i aplikacji trafia wtedy do jednego commita, a budowanie aplikacji
  nie wymaga Node.js. Schemat bazy jest w pliku `server/schema.ts` i trafia na serwer skryptem
  `npm run deploy`. Nie Appwrite CLI: zapisuje klucz API w globalnych ustawieniach użytkownika i umie usuwać kolumny.
- **W aplikacji** nowy port w `crates/core` i adapter w `crates/cloud`. Kolejka z `crates/engine/src/uploads.rs` dalej wysyła pliki na Drive;
  po niej dochodzi krok „opublikuj opis”.

### Przełączanie serwera

Dwa ustawienia: adres API i identyfikator projektu, np. `http://localhost:8090/v1` albo `https://fra.cloud.appwrite.io/v1` (Frankfurt).
Nieszyfrowane `http` jest dozwolone tylko dla `localhost`. Sesja w magazynie systemowym jest zapisana osobno dla każdej pary, więc zmiana
serwera nie wyśle jej w złe miejsce.

API jest takie samo w obu wersjach [6], ale są różnice:

| | Cloud Free | Własny (2.8.1, 18.12.2026 [22]) |
| --- | --- | --- |
| Zapora z regułami | 2 reguły [1] | Zapowiedziana, nie potwierdziłem jej w 2.8.1 [23] |
| CDN | Tak | Nie [24] |
| Limit pliku | 50 MB | 30 MB domyślnie, zmienny [25] |
| Limity zapytań | Włączone | Trzeba włączyć [26] |
| Kopie | Brak | Własne |
| Wymagania | – | 2 rdzenie, 4 GB RAM, 2 GB swap, Docker Compose 2 [22] |

Appwrite umie przenosić konta, bazę, pliki, funkcje i strony w obie strony, ale własny serwer musi być wtedy widoczny z internetu,
a daty utworzenia się zerują [27]. **Danych testowych nie przenosimy**: na Cloud wgrywamy schemat i zaczynamy od zera. Daty trzymamy
we własnych polach `created_at`.

### Tabele

Wszystkie tabele mają **puste uprawnienia**: klient nie czyta ich ani nie zapisuje wprost. Uprawnienia Appwrite tylko przyznają dostęp,
nie umieją go odebrać jednej osobie [28], więc blokowanie i ukrywanie musi sprawdzać funkcja.

| Tabela | Pola | Indeksy |
| --- | --- | --- |
| `profiles` (id = id konta) | nick, nick_key, awatar, wersja regulaminu, created_at; opis, status_enabled i stan w 6.4–6.6 | nick_key (unikalny) |
| `invites` (id = skrót kodu) | uses_left, expires_at | expires_at |
| `clips` | author_id, nick autora, tytuł, gra, widoczność, link_id, drive_file_id, długość, wymiary, obraz, miniatura, stan, likes, comments, created_at | link_id (unikalny); widoczność+stan+data; gra+widoczność+stan+data; widoczność+stan+likes; autor+data |
| `reactions` | clip_id, user_id, rodzaj (polubienie, zapisane), created_at | clip+user+rodzaj (unikalny); user+rodzaj+data |
| `comments` | clip_id, author_id, nick, treść do 500 znaków, moment w klipie, stan, created_at | clip+data; autor+data |
| `relations` (id = skrót obu kont) | jeden wiersz na parę: one_id, two_id, stan (znajomi, zaproszenie od pierwszej lub drugiej osoby, brak), blokada każdej ze stron, nick każdej z zaproszenia lub blokady, version, changed_at | one_id; two_id |
| `status` (id = id konta) | gra, expires_at | expires_at |
| `notifications` | user_id, rodzaj, actor_id, clip_id, przeczytane, created_at | user+data |
| `reports` | cel, zgłaszający lub e-mail, powód, treść, stan, created_at | stan+data; cel |
| `moderation_log` | zgłoszenie, cel, moderator, działanie, uzasadnienie, created_at | cel+data |
| `counters` (id = skrót: co, kto, okres) | liczba, expires_at; wiersz `accounts` liczy konta | expires_at |
| `deletions` (id = id konta) | done, created_at | done; created_at |

Zbudowane są `profiles`, `invites`, `relations`, `status`, `counters` i `deletions`; resztę dodają taski, które jej potrzebują. Zaproszenie, miejsce w limicie i profil
zmieniają się w jednej transakcji, więc ostatnie miejsce dostaje jedna osoba, a nieudana próba nie zużywa zaproszenia.

**Para osób to jeden wiersz.** Dwa zaproszenia wysłane naraz albo blokada w trakcie przyjmowania trafiają w ten sam wiersz, a `version` przepuszcza tylko
jedną zmianę; druga zaczyna od nowa. Z osobnych wierszy na zaproszenie, znajomość i blokadę mogłyby powstać stany sprzeczne. Obserwowanie dojdzie w 6.4
jako dodatkowe pola.

Jeden bucket `images` na obrazy i awatary, także bez uprawnień do zapisu dla klienta. W 6.2 jest całkiem zamknięty, a własny awatar oddaje funkcja `api`. Obrazy klipów publicznych i „z linkiem” są czytelne
dla każdego, kto zna losowy identyfikator. Obrazy klipów „dla znajomych” otwiera krótko ważny token pliku [29].

### Operacje

| Operacja | Droga |
| --- | --- |
| Logowanie, sesja, wylogowanie | Aplikacja wprost do Appwrite Auth |
| Wysłanie, udostępnienie i wyłączenie udostępniania filmu | Aplikacja wprost do Google Drive, tokenem autora |
| Profil, publikacja, zmiana widoczności, cofnięcie | Funkcja `api` |
| Feed, wyszukiwanie, profil, strona klipu w aplikacji | Funkcja `api`, po 20 pozycji, z kursorem |
| Polubienie, zapis, komentarz, obserwowanie, zaproszenie, blokada, status | Funkcja `api`; liczniki w transakcji |
| Zgłoszenie, moderacja, eksport, usunięcie konta | Funkcja `api` |
| Strona klipu w przeglądarce | Strona `www`, tylko klipy publiczne i „z linkiem” |
| Usuwanie wygasłych danych, dokończenie usuwania kont | Funkcja `jobs`, co godzinę |

- **Feed bez algorytmu:** „Dla Ciebie” to najnowsze publiczne klipy, „Obserwowani” to najnowsze od obserwowanych, „Popularne teraz” to
  najwięcej polubień z ostatnich 7 dni.
- **Nie używamy Realtime.** Aplikacja odświeża widok przy otwarciu i na życzenie. Oszczędza to limit połączeń i odczyty.
- **„Dla znajomych”** decyduje, komu pokażemy klip i jego adres. Nie zabezpiecza pliku: znajomy może przekazać dalej adres Drive. Aplikacja mówi o tym przy wyborze.

### Znajomi, blokady i status

- **Szukanie tylko po całym nicku**, przy zaproszeniu. Nie ma wyszukiwarki ani listy osób. Aplikacja dostaje identyfikator relacji, nigdy konta.
- **Zablokowana osoba widzi to samo, co po usunięciu ze znajomych.** Jej nowe zaproszenie serwer przyjmuje jako wysłane, ale adresat go nie widzi.
  Po odblokowaniu zaproszenie się pojawia. Nick osoby spoza znajomych na liście to ten z chwili zaproszenia lub blokady, więc zmiana nicku niczego nie zdradza.
- **Online** znaczy: okno MedalCraft jest otwarte albo trwa gra. Sama ikona w zasobniku niczego nie wysyła.
- **Status** to jeden wiersz na konto, nadpisywany. Nie ma historii gier. Wygasłego serwer nie pokazuje, a `jobs` go kasuje.
- **Zgoda dotyczy konta i komputera.** Wylogowanie, usunięcie konta i zmiana serwera wyłączają status w aplikacji.

Znane ograniczenia: limity znajomych i zaproszeń można przekroczyć o kilka przy zapytaniach wysłanych w tej samej chwili; osoba, która usunie konto i dostanie
nowe zaproszenie do MedalCraft, omija dawne blokady; kto zaakceptował poprzednią wersję regulaminu, nie jest pytany ponownie (do rozstrzygnięcia w 6.6 ⚖).

### Logowanie

1. Aplikacja otwiera przeglądarkę i nasłuchuje na losowym porcie `localhost`, tak jak dziś przy Google.
2. Appwrite prowadzi logowanie u dostawcy i odsyła jednorazowy sekret, który aplikacja od razu wymienia na sesję.
3. Aplikacja sprawdza losowy `state`, który Appwrite odsyła bez zmian także przy odmowie. Sesja trafia do magazynu systemowego.

**To nie jest PKCE między aplikacją a Appwrite.** Ten sposób logowania Appwrite go nie ma; chronią nas `state`, `localhost` i jednorazowy sekret [30].
Pełne PKCE z dowolnym portem `localhost` daje Appwrite jako serwer OAuth2 [31], ale wymaga własnej strony zgody i jej utrzymania.
Zalecam prostszą drogę.

**Sprawdzone w 6.2 na Appwrite 2.8.1:** po dodaniu platformy `localhost` powrót działa na dowolny port, także pod `127.0.0.1`, a obcy adres dostaje 400.
Sekret jest ważny minutę i działa raz. Wymiana zwraca sesję tylko w ciasteczku `a_session_<projekt>`; pole `secret` jest puste. Aplikacja odczytuje je
i wysyła dalej w nagłówku `X-Appwrite-Session`.

## 4. Bezpieczeństwo

| Sekret | Gdzie jest |
| --- | --- |
| Client secret Discorda | Ustawienia logowania w projekcie Appwrite |
| Klucz API funkcji i strony | Tymczasowy, tworzony przez Appwrite dla każdego wywołania, z minimalnymi uprawnieniami [32] |
| Hasło do konsoli Appwrite | Menedżer haseł właściciela, z logowaniem dwuskładnikowym |
| Sesja użytkownika, token Google | Magazyn systemowy na komputerze użytkownika |
| Klucze lokalnego Appwrite | `server/.env.local`, poza Gitem |

**Klient nigdy nie dostaje:** klucza API, client secret, cudzego e-maila, listy blokad innych osób, adresu Drive klipu, którego nie wolno mu widzieć,
ani treści zgłoszeń. Serwer nigdy nie dostaje tokenu Google autora.

- **Tożsamość** funkcja bierze z nagłówka dodanego przez Appwrite, nigdy z treści zapytania. Każda operacja sprawdza właściciela.
- **Limity zapytań.** Własne liczniki w `counters` na konto. Jedna reguła zapory ogranicza `api`, druga stronę `www`; więcej plan nie daje.
- **Nadużycia.** Zaproszenia, limit kont, konto Discorda, brak załączników i linków klikalnych w komentarzach. Funkcja przyjmuje tylko
  identyfikator Drive, a nie dowolny adres, i sama tworzy adres odtwarzacza.
- **Wyczerpanie limitu** przez kogoś złośliwego jest możliwe. Mała powierzchnia ataku (same obrazy) zmniejsza to ryzyko, ale go nie usuwa.
- **Blokada** działa w obie strony: zablokowana osoba nie widzi profilu, klipów, komentarzy ani statusu. Klip publiczny nadal otworzy
  w przeglądarce bez logowania. Aplikacja musi to powiedzieć wprost.
- **Linki niepubliczne** mają losowy identyfikator 128 bitów, nie są indeksowane (`noindex`) i nie pojawiają się w feedzie ani na profilu. Odtwarzacz
  Google ładuje się po kliknięciu, więc samo otwarcie strony nie zdradza niczego Google.
- **Odwołanie linku:** serwer od razu odpowiada 404 i kasuje obrazy, a aplikacja autora usuwa na Drive uprawnienie „każdy z linkiem”. Bez sieci
  lub po wylogowaniu z Google aplikacja pokazuje „Film nadal ma otwarty link na Google Drive” i ponawia. Ponowna publikacja daje nowy link.
- **Czego odwołanie nie cofnie:** pobranych kopii i kopii w Discordzie. Przeglądarka może też trzymać obraz do 45 dni [33].
- **Metadane.** Przed publikacją powstaje kopia bez ścieżek, nazwy komputera i danych programu; nazwa pliku na Drive jest neutralna.

## 5. Prywatność i moderacja

To opis techniczny, **nie porada prawna**. Znak ⚖ oznacza sprawę dla prawnika.

| Dane | Po co | Jak długo |
| --- | --- | --- |
| Id konta Discord, e-mail, nick, awatar | Logowanie i profil. Appwrite zawsze prosi Discorda o e-mail; nikomu go nie pokazujemy | Do usunięcia konta |
| Opisy klipów, obrazy, adres Drive | Strona klipu | Do cofnięcia publikacji |
| Komentarze, polubienia, znajomi, blokady | Funkcje społeczności | Do usunięcia lub końca konta |
| Status i nazwa gry | Znajomi widzą, że grasz. Domyślnie wyłączony i wtedy nic nie jest wysyłane | Ważny 15 minut, kasowany do godziny później |
| Powiadomienia | Lista w aplikacji | 30 dni |
| Adres IP | Zapisuje go Appwrite: w sesjach i w dzienniku wywołań funkcji. Nasze liczniki są na konto, bez IP | W sesjach do wylogowania lub usunięcia konta. Z dziennika `jobs` usuwa wpisy starsze niż godzina ([szczegóły](#adresy-ip-po-usunięciu-konta)) |
| Zgłoszenia i decyzje moderacji | Odwołania i dowód działania ⚖ | 12 miesięcy ⚖ |
| Zgoda na regulamin | Dowód akceptacji | Do końca konta ⚖ |

- **Czego nie zbieramy:** plików z biblioteki, listy gier, czasu gry, danych o sprzęcie i statystyk użycia.
- **Region:** Frankfurt [34]. Appwrite udostępnia umowę powierzenia danych (DPA) do podpisania [35] ⚖.
- **Eksport:** przycisk w ustawieniach zapisuje plik JSON z własnymi danymi. Filmy są już na Drive autora.
- **Usunięcie konta:** profil i klipy znikają od razu, resztę kasuje `jobs` najpóźniej w 24 godziny. Aplikacja proponuje osobno usunięcie filmów z Drive,
  domyślnie nie rusza plików. Klipy na dysku zostają.
- **Kopie zapasowe:** plan Free ich nie ma [1]. Proponuję raz w tygodniu, przy wizycie w konsoli, zaszyfrowany eksport bazy na dysk właściciela.
  Trzymamy 4 ostatnie, więc usunięte dane znikają z kopii do 28 dni. Po odtworzeniu kopii `deletions` ponawia usunięcia; tę tabelę trzymamy poza kopią. Eksport też zużywa odczyty.
  Appwrite prowadzi dodatkowo własne kopie awaryjne przez 7 dni [36].
- **Wiek:** próg 16 lat wynika z art. 8 RODO dla zgody dziecka; państwo może go obniżyć do 13 [37]. Czy zgoda jest tu właściwą podstawą
  i czy wystarczy pytanie o wiek ⚖.
- **Regulamin i polityka prywatności** prostym językiem, bo użytkownicy mogą być niepełnoletni ⚖.

### Adresy IP po usunięciu konta

Sprawdzone w 6.2 na lokalnym serwerze. Po usunięciu konta nie ma go w bazie PostgreSQL. Dziennik wywołań (identyfikator konta, adres IP, godzina) Appwrite
trzyma osobno, w ClickHouse. Wpis usunięty przez API jest niewidoczny od razu, ale z dysku znika dopiero po dwukrotności czasu przechowywania, fabrycznie po 28 dniach.
Lokalnie ustawiamy 10 godzin, czyli usunięcie po około dobie. **Na Cloud nie mamy na to wpływu**: przed przejściem trzeba sprawdzić, jak długo Appwrite
trzyma taki dziennik, i wpisać to do polityki prywatności ⚖.

### Moderacja

Na każdym klipie, komentarzu i profilu jest „Zgłoś”, a na stronie klipu formularz działa bez konta. Zgłoszona treść może zostać ukryta jednym kliknięciem.
Każda decyzja ma uzasadnienie, trafia do historii, a autor dostaje informację i może się odwołać. Moderatorem jest na start właściciel;
cel to odpowiedź w 72 godziny. **Ukrycie klipu nie usuwa filmu z cudzego Drive**; to trzeba zgłosić Google.

Unijny akt o usługach cyfrowych (DSA) wymaga od firm hostingowych m.in. punktu kontaktowego (art. 11–12), jasnych zasad (art. 14), zgłaszania nielegalnych
treści (art. 16), uzasadniania decyzji (art. 17) i zawiadamiania o poważnych przestępstwach (art. 18). Zwolnienie małych firm z art. 19 dotyczy innej części przepisów [38].

**Pytania do prawnika** ⚖: czy hobbystyczny, darmowy serwis podlega DSA; podstawy przetwarzania i wiek; regulamin, polityka i umowy powierzenia;
muzyka i obraz z gier; głosy innych osób na nagraniu z mikrofonu; terminy przechowywania; postępowanie z treściami dotyczącymi dzieci.

## 6. Testy na lokalnym Appwrite

Serwer działa od taska 6.2. Instrukcja, także usuwania: [server-local.md](server-local.md).

- **Miejsce:** główne obrazy to około 3 GB pobierania (suma skompresowanych rozmiarów 10 obrazów z Docker Hub). Po rozpakowaniu szacuję 8–10 GB,
  dlatego rezerwujemy **20 GB**. Appwrite nie podaje wymagania dyskowego. Dziś na C: jest 93 GB wolnego, na D: 30 GB; nie sprawdzałem, na którym leżą dane Dockera.
- **Osobny projekt Compose** `medalcraft-appwrite`, wersja 2.8.1 wpisana na stałe, 16 kontenerów [23], z `DO_NOT_TRACK=1`, bo instalator domyślnie wysyła raport [22].
- **Tylko ten komputer:** port `127.0.0.1:8090`. Domyślny plik wystawia na całą sieć porty 80, 443, 8883 i 8084, więc nakładka je zamyka.
- **Dostęp do Dockera.** Appwrite do uruchamiania funkcji dostaje gniazdo Dockera, czyli może sterować wszystkimi kontenerami na komputerze. Osobny projekt
  Compose tego nie izoluje. Plik używa też stałych nazw (`appwrite`, `gateway`, `runtimes`), więc przed startem sprawdzamy, czy nic ich nie zajmuje.
- **Usunięcie:** `npm run local -- remove --yes`, bez `docker system prune`.
- **Dane:** wymyślone osoby, klipy syntetyczne, osobne `MEDALCRAFT_CONFIG`. Film podstawia atrapa Drive z istniejących testów.

| Test | Oczekiwany wynik |
| --- | --- |
| Zapytania wprost do tabel i bucketu, z sesją i bez | Odmowa |
| Cudzy klip: zmiana, cofnięcie, adres Drive klipu „dla znajomych” | Odmowa |
| Blokada, wyłączony status | Brak danych w odpowiedzi i w bazie |
| Strona klipu pobrana bez JavaScriptu | Komplet `og:title` i `og:image`; po cofnięciu 404 |
| 150 sztucznych osób, miesiąc ruchu | Zmierzone odczyty nie większe niż w szacunku |
| Licznik na 80%, 95% i wyłączony serwer | Komunikaty z części 2, nagrywanie działa |
| Usunięcie konta i odtworzenie kopii | Nic po koncie nie zostaje |

Lokalnie nie da się sprawdzić karty na prawdziwym Discordzie (nie widzi `localhost`), limitów planu, CDN ani usypiania. To pierwsza lista kontrolna po przejściu na Cloud.

## 7. Czego nie robimy i ryzyka

**Nie robimy:** filmów w Appwrite Cloud Free, wiadomości prywatnych, powiadomień na żywo, algorytmu polecającego, reklam, telemetrii, płatności,
automatycznego publikowania, ikon znajomych na sidebarze, liczenia wyświetleń, obchodzenia usypiania projektu ani dodatkowych darmowych kont Appwrite.

| Ryzyko | Co robimy |
| --- | --- |
| Zapomniana wizyta w konsoli i uśpienie projektu | [Do ustalenia](#otwarte-przed-przejściem-na-cloud) przed przejściem na Cloud; aplikacja lokalna działa dalej |
| Appwrite zmienia darmowy plan | Schemat i kod w repo, eksport co tydzień, przenośność na własny serwer |
| Limit wyczerpany przed końcem miesiąca | Progi 80% i 95%, limit kont |
| Google blokuje popularny klip lub osadzanie | Komunikat z odnośnikiem do Drive; próba przed budową 6.3 |
| Ludzie oczekują odtwarzacza w Discordzie | „Kopiuj plik”; później program open source lub R2 |
| Ujawnienie nazwy konta Google autora | Sprawdzenie na koncie testowym i ostrzeżenie |
| Moderacja przerasta jedną osobę | Zaproszenia, mały limit kont, możliwość wyłączenia publikacji |
| Szacunki są zgadywaniem | Pomiar po 2 tygodniach i korekta limitów |

**Niepotwierdzone:** limit rozmiaru filmu i czas kopii w Discordzie; stabilność osadzania z Drive, limity odtworzeń i widoczność autora; czy wysyłanie danych
liczy się do transferu Appwrite (przyjąłem, że tak); czy baza wlicza się do 2 GB; dokładny kod błędu po wyczerpaniu limitu; rozmiar rozpakowanych obrazów Dockera.

## Źródła

Wszystkie sprawdzone 23.12.2026.

1. [Cennik Appwrite](https://appwrite.io/pricing) ([wersja tekstowa](https://appwrite.io/pricing.md))
2. [Appwrite: plan Free i skutki przekroczenia](https://appwrite.io/docs/advanced/billing/free)
3. [Discord: podgląd linków](https://docs.discord.com/developers/link-previews/overview)
4. [Appwrite: usypianie po 7 dniach](https://appwrite.io/changelog/entry/2026-02-20-1)
5. [Appwrite: usuwanie po 90 dniach uśpienia](https://appwrite.io/changelog/entry/2026-06-29)
6. [Appwrite: własny serwer a Cloud](https://appwrite.io/docs/advanced/self-hosting)
7. [Google Drive: pobieranie plików](https://developers.google.com/workspace/drive/api/guides/manage-downloads)
8. [Google Drive: odtwarzanie wideo](https://support.google.com/drive/answer/2423694?hl=en)
9. [Google: 15 GB na koncie](https://support.google.com/drive/answer/9312312?hl=en)
10. [Google Drive: zakresy](https://developers.google.com/workspace/drive/api/guides/api-specific-auth)
11. [Google: weryfikacja aplikacji](https://support.google.com/cloud/answer/13463073?hl=en)
12. [Google: tryb testowy](https://support.google.com/cloud/answer/15549945?hl=en)
13. [Google: wygasanie tokenów](https://developers.google.com/identity/protocols/oauth2)
14. [Google Drive: limity i opłaty API](https://developers.google.com/workspace/drive/api/guides/limits)
15. [Discord: struktura podglądu wideo](https://docs.discord.com/developers/resources/message)
16. [Appwrite: liczenie odczytów i zapisów](https://appwrite.io/docs/advanced/billing/database-reads-and-writes)
17. [Appwrite: program open source](https://appwrite.io/docs/advanced/billing/oss)
18. [Cloudflare R2: cennik](https://developers.cloudflare.com/r2/pricing/)
19. [Cloudflare R2: pierwsze kroki](https://developers.cloudflare.com/r2/get-started/)
20. [Cloudflare R2: publiczne pliki](https://developers.cloudflare.com/r2/buckets/public-buckets/)
21. [Appwrite Sites: domeny](https://appwrite.io/docs/products/sites/domains)
22. [Appwrite: instalacja i wymagania](https://appwrite.io/docs/advanced/self-hosting/installation), [wydania](https://github.com/appwrite/appwrite/releases)
23. [Appwrite 2.0 na własnym serwerze](https://appwrite.io/blog/post/appwrite-2-self-hosted), [zapora](https://appwrite.io/docs/products/firewall)
24. [Appwrite: CDN](https://appwrite.io/docs/products/network/cdn)
25. [Appwrite: zmienne środowiskowe](https://appwrite.io/docs/advanced/self-hosting/configuration/environment-variables)
26. [Appwrite: limity zapytań na własnym serwerze](https://appwrite.io/docs/advanced/self-hosting/production/rate-limits)
27. [Appwrite: przenoszenie na Cloud](https://appwrite.io/docs/advanced/migrations/self-hosted)
28. [Appwrite: uprawnienia](https://appwrite.io/docs/advanced/security/permissions)
29. [Appwrite: tokeny plików](https://appwrite.io/docs/products/storage/file-tokens)
30. [Appwrite: logowanie OAuth2](https://appwrite.io/docs/products/auth/oauth2), [kod 2.8.1](https://github.com/appwrite/appwrite/blob/2.8.1/src/Appwrite/Platform/Modules/Account/Http/Account/Tokens/OAuth2/Get.php)
31. [Appwrite jako serwer OAuth2](https://appwrite.io/docs/products/auth/oauth-server)
32. [Appwrite Sites: klucz tymczasowy](https://appwrite.io/docs/products/sites/develop), [Functions](https://appwrite.io/docs/products/functions/develop)
33. [Appwrite 2.8.1: nagłówki pliku](https://github.com/appwrite/appwrite/blob/2.8.1/src/Appwrite/Platform/Modules/Storage/Http/Buckets/Files/View/Get.php)
34. [Appwrite: regiony](https://appwrite.io/docs/products/network/regions)
35. [Appwrite: RODO i DPA](https://appwrite.io/docs/advanced/security/gdpr)
36. [Appwrite: kopie zapasowe](https://appwrite.io/docs/advanced/security/backups)
37. [RODO, art. 8](https://eur-lex.europa.eu/legal-content/PL/TXT/?uri=CELEX:32016R0679)
38. [DSA](https://eur-lex.europa.eu/legal-content/PL/TXT/?uri=CELEX:32022R2065)
