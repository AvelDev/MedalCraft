# Reporting security problems

Report vulnerabilities through GitHub private vulnerability reporting: open the
[Security tab](https://github.com/AvelDev/MedalCraft/security) of the repository and choose “Report a vulnerability”.
Do not describe a vulnerability in a public issue, and do not post secrets or user data there.

The app does not provide a network service; during sign-in it listens once on 127.0.0.1.
Tokens, upload session URLs, window titles and user paths should not reach the logs.
Capture and upload require an explicit choice by the user.
