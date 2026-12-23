# Lokalny serwer społeczności

Appwrite do pracy nad kontami, tylko na tym komputerze. Projekt i decyzje: [server.md](server.md). Kod: folder `server/`.

Potrzebne: Docker z Compose 2, Node.js 22.18 lub nowszy, około 20 GB miejsca, wolny port 8090. Skrypty zakładają Docker Desktop.

## Uruchomienie

```text
cd server
npm ci
npm run local -- up          # pobiera obrazy, sprawdza kolizje nazw i portów, startuje
node scripts/project.ts      # zakłada właściciela konsoli, projekt i klucz (raz)
npm run deploy               # schemat, uprawnienia, funkcje; można powtarzać
npm run invite -- 3          # trzy zaproszenia ważne 14 dni; serwer zna tylko ich skróty
```

W aplikacji: Ustawienia → Społeczność, adres `http://localhost:8090/v1`, projekt `medalcraft`.

- Hasła i klucze losuje `up` i zapisuje w `server/.env.local`. Tego pliku i folderu `server/.local/` nie ma w Gicie. Tam jest też hasło do konsoli
  (`MEDALCRAFT_CONSOLE_PASSWORD`), którą otwiera `http://localhost:8090`.
- `npm run local -- check` pokazuje wystawione porty i kończy się błędem, gdy któryś nie jest na `127.0.0.1`. Fabryczny plik Appwrite otwiera na całą sieć
  80, 443, 8883 i 8084; `server/compose.override.yml` zostawia tylko `127.0.0.1:8090`.
- Appwrite dostaje gniazdo Dockera, czyli może sterować wszystkimi kontenerami na komputerze. Uruchamiaj go tylko na czas pracy.

## Zatrzymanie i usunięcie

`npm run local -- stop` zatrzymuje wszystko, dane zostają. `up` wznawia.

`npm run local -- remove --yes` usuwa kontenery, sieci, wolumeny z danymi, `server/.env.local` i `server/.local/`. Funkcje działają w kontenerach
spoza Compose; skrypt znajduje je po nazwach `exc1-medalcraft-…` i `job-medalcraft-…`. Obrazy zostają, bo mogą służyć czemuś innemu. Lista:

```text
docker images | grep -E "appwrite|open-?runtimes|traefik|clickhouse|redis"
docker image rm <nazwa:wersja>      # po obejrzeniu listy, bez docker system prune
```

Wersje z tego serwera: `appwrite/appwrite:2.8.1` (także `-worker-executions` i `-worker-mails`), `appwrite/new:1.2.401-self-hosted`, `appwrite/geo:0.3.2`,
`appwrite/browser:0.3.10`, `appwrite/postgres:0.1.0`, `ghcr.io/appwrite/exiftool:0.1.1`, `ghcr.io/appwrite/autogravity:0.0.11`,
`openruntimes/executor:1.3.12`, `openruntimes/node:v5-22`, `ghcr.io/open-runtimes/orchestrator/{orchestrator,job-sidecar}:5.0.0`,
`traefik:3.8`, `clickhouse/clickhouse-server:26.4.3-alpine`, `redis:7.4.7-alpine`.

## Logowanie Discordem

Robi to właściciel aplikacji w Discordzie. **Client secret to hasło: nie wklejaj go do czatu, repo ani zgłoszenia.**

1. Otwórz <https://discord.com/developers/applications>, wybierz **New Application** i nazwij ją „MedalCraft”.
2. W zakładce **OAuth2** kliknij **Add Redirect** i wpisz dokładnie:
   `http://localhost:8090/v1/account/sessions/oauth2/callback/discord/medalcraft`. Zapisz.
3. Skopiuj **Client ID**. Kliknij **Reset Secret** i skopiuj **Client Secret**.
4. Otwórz w edytorze plik `server/.env.local` i dopisz dwie linie:
   ```text
   MEDALCRAFT_DISCORD_ID="…"
   MEDALCRAFT_DISCORD_SECRET="…"
   ```
5. Uruchom `npm run deploy`. Powinno wypisać „Discord is on.”.
6. W aplikacji wybierz Ustawienia → Społeczność → Zaloguj przez Discord.

Nazwy przycisków w panelu Discorda mogły się zmienić; adres powrotu odczytano z działającego serwera. Na Appwrite Cloud początek adresu będzie inny,
a secret wpisuje się w konsoli Appwrite (Auth → Settings → Discord). Bota i dodatkowych uprawnień nie trzeba.

## Testy

```text
npm run check        # typy
npm test             # funkcje na serwerze w pamięci; to robi CI
npm run test:live    # działający lokalny serwer: uprawnienia, podrobiona tożsamość, wyścigi, usuwanie
```

Testy na żywo zakładają wymyślone osoby i po sobie sprzątają. Logowanie sprawdza `test/oidc.ts`, atrapa dostawcy OpenID Connect na `127.0.0.1:8091`,
włączana w Appwrite tylko na czas testu. Aplikacja zna wyłącznie Discorda.

Appwrite ogranicza próby logowania z jednego adresu na godzinę. Po kilku przebiegach pod rząd dwa pierwsze testy kończą się błędem 429; trzeba odczekać.

`npm run test:live` wypisuje też liczbę odczytów i zapisów bazy dla operacji na znajomych i statusie.

Całą drogę w aplikacji można przejść bez Discorda i bez prawdziwej przeglądarki. Wersja deweloperska (`debug`) zapisuje adres logowania do pliku
z `MEDALCRAFT_TEST_BROWSER`, zamiast go otwierać, a `node test/browser.ts <plik> [imię | deny | state]` przechodzi logowanie na atrapie.
W wersji wydanej tej zmiennej nie ma.
