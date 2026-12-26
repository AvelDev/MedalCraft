# Współpraca

Przed PR uruchom scripts/check.sh lub scripts/check.ps1. Zależności platformowe
pozostają pod cfg(target_os) i opcjonalnymi features. Core nie importuje API OS.
Każdy blok unsafe wymaga komentarza SAFETY wyjaśniającego lifetime, wątek i własność.
Zmiany kontraktów dokumentuj w docs/architecture.md. Nie dodawaj telemetrii,
reklam, płatności ani obowiązkowego logowania. Testy GPU oznacz jako sprzętowe;
nie przedstawiaj samego cargo check jako testu funkcji nagrywania.
Wkład jest objęty GPL-3.0-or-later.
Zmianę widoczną dla użytkownika dopisz do listy zmian (docs/development.md, „Lista zmian”); CHANGELOG.md powstaje z niej.
