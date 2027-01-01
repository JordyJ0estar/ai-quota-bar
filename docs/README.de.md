<img src="../logo.png" alt="Logo von AI Quota Bar: zwei Behälter mit unterschiedlichem Füllstand" width="96">

# AI Quota Bar

[English](../README.md) · [Español](README.es.md) · [中文](README.zh.md) · [हिन्दी](README.hi.md) · [Português](README.pt.md) · [Français](README.fr.md) · [Русский](README.ru.md) · **Deutsch** · [日本語](README.ja.md)

Windows-Widget, das in einem Streifen neben der Uhr zeigt, wie viel von deinen Claude- und Gemini-Limits (5 Stunden und Woche) noch übrig ist, sowie die heute genutzten Tokens.

In Rust geschrieben. Entstanden aus dem C#-Widget [`tokens-claude-code`](https://github.com/JordyJ0estar/tokens-claude-code), das separat gepflegt wird.

## Was es zeigt

- **Streifen auf der Taskleiste:** eine Zeile pro KI, mit der Zeit bis zum 5-Stunden-Reset und dem genutzten Prozentsatz des 5-Stunden- und Wochenlimits. Ohne Berechtigung für die Claude-Limits zeigt es stattdessen die Claude-Tokens von heute und dieser Woche.
- **Panel auf einem anderen Monitor:** das schwebende Widget merkt sich, wo du es gelassen hast, inklusive Monitor. Wird dieser Monitor getrennt, wechselt es auf den Hauptbildschirm und kehrt beim erneuten Anschließen zurück. Unter Einstellungen › Fenster lässt es sich gleichzeitig mit dem Streifen anzeigen.
- **Karte beim Darüberfahren:** zeigt zusätzlich geschätzte verbleibende Tokens, Reset-Uhrzeit, heutige Tokens und den Kontext der letzten Antwort. Ein Klick hält sie offen.
- **Hinweise:** eine Windows-Benachrichtigung, wenn ein Limit 80 % überschreitet, eine weitere bei 95 % und noch eine, wenn das Kontingent erneuert wird. Die Prozentwerte lassen sich unter Einstellungen › Hinweise anpassen oder abschalten. Ein weiterer Hinweis kommt einmal pro 5-Stunden-Fenster, wenn das Kontingent beim aktuellen Tempo vor der Erneuerung aufgebraucht wäre, mit der geschätzten Uhrzeit.
- **Deine KIs benachrichtigen:** standardmäßig aus. Unter Einstellungen › Integrationen für Claude Code, Antigravity oder einen anderen Editor (Cursor, Codex, Copilot usw. über eine lokale Datei) aktivierbar, damit die gerade genutzte KI deine Restlimits und eine optionale Empfehlung erhält. Eine separate, standardmäßig ausgeschaltete Option mit eigener Berechtigung erlaubt ihr, große Aufgaben direkt per `claude` oder `agy` an Claude oder Gemini zu übergeben. Beim Ausschalten, Widerrufen oder Deinstallieren werden Hooks und Datei entfernt.
- **Nutzung:** unter Einstellungen › Nutzung die neuen Tokens jeder KI der letzten 7 Tage, der erneut gelesene Cache getrennt. Mit der Berechtigung „Projekt- und Modellnamen“ auch die Aufteilung nach Projekt und Modell sowie geschätzte Kosten zu API-Preisen: Mit einem Abo zahlst du diesen Betrag nicht.
- **Tastenkürzel:** Widget anzeigen oder ausblenden, aktualisieren, Einstellungen öffnen, auf der Taskleiste anzeigen und über anderen Fenstern anheften – aus jedem Programm heraus. Sie sind anfangs leer und werden unter Einstellungen › Tastenkürzel festgelegt.
- **Sprachen:** die Oberfläche ist in 9 Sprachen verfügbar (Spanisch, Englisch, Chinesisch vereinfacht, Hindi, Portugiesisch, Französisch, Russisch, Deutsch und Japanisch). Sie folgt deiner Windows-Sprache und lässt sich unter Einstellungen › Darstellung ändern.
- **Heller und dunkler Modus:** Das Einstellungsfenster folgt dem Windows-Modus, oder du wählst ihn unter Einstellungen › Darstellung. Widget und Menü verwenden das gewählte Design, unabhängig vom Modus.
- **Einstellungen:** Designs, Farben, Schriftart, Größe, sichtbare KIs, Autostart mit Windows und Berechtigungen.

## Installieren

Erfordert Windows 10 oder 11. Verlangt keine Administratorrechte.

### Mit einem Befehl

Öffne PowerShell und füge das ein. Es lädt die neueste Version herunter, prüft die Vollständigkeit und startet den Installer:

```powershell
irm https://raw.githubusercontent.com/JordyJ0estar/ai-quota-bar/main/obtener.ps1 -OutFile "$env:TEMP\obtener.ps1"; powershell -NoProfile -ExecutionPolicy Bypass -File "$env:TEMP\obtener.ps1"
```

### Mit deinem KI-Assistenten

Wenn du Claude Code, Antigravity oder eine andere KI nutzt, die Befehle ausführen kann, füge das ein:

```text
Installiere AI Quota Bar auf meinem Windows-PC: https://github.com/JordyJ0estar/ai-quota-bar

1. Prüfe, ob ich 64-Bit-Windows 10 oder 11 habe.
2. Lade dieses Skript in eine Datei herunter, lies es ohne es auszuführen und erkläre mir in wenigen Zeilen, was es tut:
   https://raw.githubusercontent.com/JordyJ0estar/ai-quota-bar/main/obtener.ps1
3. Wenn nichts ungewöhnlich wirkt, frag mich um Erlaubnis und führe die Datei (kein „irm | iex“, Defender blockiert das) in einem normalen PowerShell-Fenster ohne Administratorrechte und ohne Sandbox aus. Wenn du keins öffnen kannst, gib mir den Befehl zum selbst Einfügen.
4. Warte: Der Installer öffnet Dialoge, die ich selbst beantworte. Antworte nicht für mich und akzeptiere keine Berechtigungen in meinem Namen.
5. Prüfe danach, ob %LOCALAPPDATA%\AIQuotaBar\AIQuotaBar.exe existiert und ob der Prozess AIQuotaBar läuft.
6. Falls etwas fehlschlägt, zeige mir den genauen Fehler. Deaktiviere weder das Antivirusprogramm noch andere Windows-Schutzfunktionen.

Öffne und zeige meine Claude- oder Google-Anmeldedaten nicht: Das Widget braucht das nicht.
```

### Manuell

1. Lade die neueste Version [AIQuotaBar.zip](https://github.com/JordyJ0estar/ai-quota-bar/releases/latest/download/AIQuotaBar.zip) herunter.
2. Rechtsklick auf die Zip-Datei › „Alle extrahieren“.
3. Öffne `instalar.cmd`, wähle deine Optionen und klicke auf „Installieren“.

Das Programm ist nicht signiert, daher zeigt Windows beim Öffnen möglicherweise eine Warnung: „Weitere Informationen“ › „Trotzdem ausführen“.

### Aktualisieren oder entfernen

Zum Aktualisieren installiere einfach erneut über einen der drei Wege: Deine Einstellungen und Berechtigungen bleiben erhalten. Die installierte Version steht in den Einstellungen unten links; daneben fragt „Nach Updates suchen“ sofort nach. Gibt es eine neuere, benachrichtigt dich Windows einmal, und dort erscheint die Schaltfläche „Aktualisieren“: Sie lädt die ZIP-Datei von GitHub, prüft deren SHA-256 und öffnet das Installationsprogramm, in dem du bestätigst. Ohne deinen Klick lädt oder installiert das Widget nie etwas. Die Prüfsumme erkennt beschädigte Downloads, stammt aber aus derselben Quelle wie die ZIP-Datei: Vor einem gekaperten GitHub-Konto würde sie nicht schützen.

Zum Entfernen: „AI Quota Bar deinstallieren“ im Startmenü.

## Woher die Daten kommen

Jede Quelle wird über eine eigene Berechtigung aktiviert. Beim ersten Öffnen zeigt ein einziges Fenster alle Berechtigungen, zunächst ausgeschaltet, und du entscheidest über jede einzeln; später änderst du sie unter Einstellungen › Berechtigungen. Die Berechtigung für Claude-Tokens ist erforderlich und lässt sich nur durch Widerrufen aller Berechtigungen entfernen.

| Daten | Quelle |
|---|---|
| Claude-Tokens | Lokale Protokolle von Claude Code. Es werden nur Zähler und Zeitstempel gelesen. |
| Claude-Limits | `api.anthropic.com`, über die Sitzung von Claude Code. Das Token wird nur im Arbeitsspeicher verwendet und nicht gespeichert. |
| Gemini-Limits | `agy usage`, aus der Antigravity-CLI. |
| Gemini-Tokens | Lokale Datenbanken von Antigravity. Es werden nur Zähler und Zeitstempel gelesen. |
| Projekt- und Modellnamen | Dieselben lokalen Protokolle von Claude Code und Antigravity. Aus, bis du es aktivierst. Es wird nur der Ordnername gespeichert, nicht der Pfad, und er verlässt deinen PC nicht. |
| Neue Version | `api.github.com`, alle 6 Stunden, beim Öffnen der Einstellungen und wenn du „Nach Updates suchen“ drückst. Die ZIP-Datei kommt von `github.com`, nur wenn du „Aktualisieren“ drückst. Sendet keine persönlichen Daten; GitHub sieht deine IP, wie jede Website. |
| Deine KIs benachrichtigen | Standardmäßig aus; aktivierbar unter Einstellungen › Integrationen. Fügt Hooks in `~/.claude/settings.json` oder `~/.gemini/config/hooks.json` hinzu (legt zuvor `.aiquotabar.bak` an) oder pflegt `%APPDATA%\ai-quota-bar\ai-quotas.md` für andere Editoren – nur Prozentsätze und Reset-Zeiten. Wird beim Ausschalten, Widerrufen oder Deinstallieren entfernt. |

Die Prüfung auf neue Versionen fragt als Einzige beim Öffnen nicht nach einer Berechtigung: Sie ist standardmäßig aktiv und lässt sich unter Einstellungen › Hinweise ausschalten.

Das lokale Format von Antigravity und die Abfrage der Claude-Limits sind nicht dokumentiert: Nach einem Update werden diese Daten eventuell nicht mehr angezeigt.

## Wenn die Claude-Sitzung abläuft

Ohne aktive Sitzung lassen sich die Limits nicht abrufen. Karte und Rechtsklick-Menü zeigen dann „Neu verbinden“: Mit einem Klick sendet Claude Code eine minimale Nachricht, die die Sitzung erneuert. Dafür muss Claude Code installiert sein; es verbraucht sehr wenig Kontingent und kann das 5-Stunden-Fenster starten. Ohne deinen Klick wird niemals etwas gesendet. Reicht das nicht aus, öffnet sich die Anmeldung von Claude Code.

## Entwicklung

Anleitungen zum Bauen aus dem Quellcode und zum Veröffentlichen findest du im Abschnitt [Development](../README.md#development) der englischen Version.

## Mitwirkende

Erstellt von [JordyJ0estar](https://github.com/JordyJ0estar). Entstanden aus dem C#-Widget, für das GonzaloCaroK den Taskleistenmodus entwickelt hat, auf dem der Streifen basiert.

## Lizenz

Du darfst es kostenlos nutzen, ändern und weitergeben, aber nicht verkaufen, auch nicht in geänderter Form: [MIT mit Commons Clause](../LICENSE). Eine Übertragung in eine andere Programmiersprache, von Hand oder mit KI, gilt als geänderte Version: Die Urheberhinweise müssen erhalten bleiben, und sie darf nicht verkauft werden. Die Namen und Logos von Claude und Gemini gehören ihren Inhabern; dieses Projekt steht in keiner Verbindung zu Anthropic oder Google.
