<img src="../logo.png" alt="Logo d'AI Quota Bar : deux jauges à des niveaux différents" width="96">

# AI Quota Bar

[English](../README.md) · [Español](README.es.md) · [中文](README.zh.md) · [हिन्दी](README.hi.md) · [Português](README.pt.md) · **Français** · [Русский](README.ru.md) · [Deutsch](README.de.md) · [日本語](README.ja.md)

Widget Windows qui affiche ce qu'il vous reste de vos limites Claude et Gemini (5 heures et hebdomadaire) dans un bandeau à côté de l'horloge, ainsi que les tokens utilisés aujourd'hui.

Écrit en Rust. Né du widget en C# [`tokens-claude-code`](https://github.com/JordyJ0estar/tokens-claude-code), qui est maintenu à part.

## Ce qu'il affiche

- **Bandeau dans la barre des tâches :** une ligne par IA, avec le temps restant avant la réinitialisation de 5 heures et le pourcentage utilisé des limites sur 5 heures et hebdomadaire. Sans autorisation pour les limites Claude, il affiche ses tokens du jour et de la semaine.
- **Panneau sur un autre écran :** le widget flottant retient l'endroit où vous l'avez laissé, y compris l'écran. Si cet écran est débranché, il passe sur l'écran principal et retrouve sa place à la reconnexion. Dans Paramètres › Fenêtre, vous pouvez l'afficher en même temps que le bandeau.
- **Carte au survol :** affiche en plus une estimation des tokens restants, l'heure de réinitialisation, les tokens du jour et le contexte de la dernière réponse. Un clic la garde ouverte.
- **Alertes :** une notification Windows lorsqu'une limite dépasse 80 % puis 95 %, et une autre lorsque ce quota se renouvelle. Les seuils se règlent dans Paramètres › Alertes, où les alertes peuvent aussi être désactivées. Une autre alerte, une fois par fenêtre de 5 heures, arrive si, à ce rythme, le quota serait épuisé avant son renouvellement, avec l'heure estimée.
- **Avertir vos IA :** désactivé par défaut. S'active dans Paramètres › Intégrations pour Claude Code, Antigravity ou un autre éditeur (Cursor, Codex, Copilot, etc., via un fichier local) afin que l'IA utilisée reçoive vos limites restantes et une recommandation facultative. Une option distincte, désactivée par défaut et avec sa propre autorisation, lui permet de confier directement les grandes tâches à Claude ou Gemini via `claude` ou `agy`. Le désactiver, révoquer ou désinstaller retire les hooks et le fichier.
- **Utilisation :** dans Paramètres › Utilisation, les nouveaux tokens de chaque IA sur les 7 derniers jours, avec le cache relu à part. Si vous activez l'autorisation « Noms de projet et de modèle », aussi la répartition par projet et par modèle et un coût estimé aux tarifs de l'API : avec un abonnement, vous ne payez pas ce montant.
- **Raccourcis clavier :** afficher ou masquer le widget, actualiser, ouvrir Paramètres, afficher dans la barre des tâches et épingler au-dessus des autres fenêtres, depuis n'importe quel programme. Ils sont vides par défaut et se définissent dans Paramètres › Raccourcis.
- **Langues :** l'interface est disponible en 9 langues (espagnol, anglais, chinois simplifié, hindi, portugais, français, russe, allemand et japonais). Elle suit la langue de Windows et se modifie dans Paramètres › Apparence.
- **Mode clair et sombre :** la fenêtre Paramètres suit le mode de Windows, ou vous le choisissez dans Paramètres › Apparence. Le widget et son menu utilisent le thème choisi, quel que soit le mode.
- **Paramètres :** thèmes, couleurs, police, taille, IA visibles, démarrage avec Windows et autorisations.

## Installer

Nécessite Windows 10 ou 11. Ne demande pas de droits administrateur.

### Avec une commande

Ouvrez PowerShell et collez ceci. La commande télécharge la dernière version, vérifie son intégrité et lance l'installateur :

```powershell
irm https://raw.githubusercontent.com/JordyJ0estar/ai-quota-bar/main/obtener.ps1 -OutFile "$env:TEMP\obtener.ps1"; powershell -NoProfile -ExecutionPolicy Bypass -File "$env:TEMP\obtener.ps1"
```

### Avec votre assistant IA

Si vous utilisez Claude Code, Antigravity ou une autre IA capable d'exécuter des commandes, collez ceci :

```text
Installe AI Quota Bar sur mon Windows : https://github.com/JordyJ0estar/ai-quota-bar

1. Vérifie que j'utilise Windows 10 ou 11 en 64 bits.
2. Télécharge ce script dans un fichier, lis-le sans l'exécuter et dis-moi en quelques lignes ce qu'il fait :
   https://raw.githubusercontent.com/JordyJ0estar/ai-quota-bar/main/obtener.ps1
3. Si rien ne te semble suspect, demande-moi l'autorisation et exécute ce fichier (n'utilise pas « irm | iex », Defender le bloque) dans une fenêtre PowerShell normale, sans droits administrateur ni sandbox. Si tu ne peux pas en ouvrir une, donne-moi la commande pour que je la colle moi-même.
4. Attends : l'installateur ouvre des fenêtres auxquelles je réponds moi-même. Ne réponds pas et n'accepte pas d'autorisations à ma place.
5. Une fois terminé, vérifie que %LOCALAPPDATA%\AIQuotaBar\AIQuotaBar.exe existe et que le processus AIQuotaBar est en cours d'exécution.
6. En cas d'échec, affiche l'erreur exacte. Ne désactive pas l'antivirus ni les autres protections de Windows.

N'ouvre pas et n'affiche pas mes identifiants Claude ou Google : le widget n'a pas besoin que tu le fasses.
```

### À la main

1. Téléchargez [AIQuotaBar.zip](https://github.com/JordyJ0estar/ai-quota-bar/releases/latest/download/AIQuotaBar.zip), la dernière version.
2. Clic droit sur l'archive zip › « Extraire tout ».
3. Ouvrez `instalar.cmd`, choisissez vos options et cliquez sur « Installer ».

Le programme n'est pas signé : Windows peut afficher un avertissement à l'ouverture. Cliquez sur « Informations complémentaires » › « Exécuter quand même ».

### Mettre à jour ou désinstaller

Pour mettre à jour, relancez l'installation par l'une des trois méthodes : vos paramètres et autorisations sont conservés. La version installée apparaît en bas à gauche de Paramètres ; à côté, « Vérifier les mises à jour » interroge GitHub immédiatement. Si une version plus récente existe, Windows vous avertit une fois et le bouton « Mettre à jour » y apparaît : il télécharge le zip depuis GitHub, vérifie son SHA-256 et ouvre l'installateur, où vous confirmez. Le widget ne télécharge et n'installe jamais rien sans votre clic. L'empreinte détecte les téléchargements endommagés, mais elle vient du même endroit que le zip : elle ne vous protégerait pas si le compte GitHub était compromis.

Pour le supprimer : « Désinstaller AI Quota Bar » dans le menu Démarrer.

## D'où viennent les données

Chaque source s'active avec sa propre autorisation. Au premier lancement, une seule fenêtre les affiche toutes, désactivées, et vous décidez une par une ; elles se modifient ensuite dans Paramètres › Autorisations. Celle des tokens Claude est obligatoire et ne se retire qu'en révoquant toutes les autorisations.

| Donnée | Source |
|---|---|
| Tokens Claude | Journaux locaux de Claude Code. Seuls les compteurs et horodatages sont lus. |
| Limites Claude | `api.anthropic.com`, avec la session Claude Code. Le jeton est utilisé en mémoire et n'est pas enregistré. |
| Limites Gemini | `agy usage`, depuis la CLI d'Antigravity. |
| Tokens Gemini | Bases locales d'Antigravity. Seuls les compteurs et horodatages sont lus. |
| Noms de projet et de modèle | Les mêmes journaux locaux de Claude Code et d'Antigravity. Désactivé jusqu'à ce que vous l'activiez. Seul le nom du dossier est conservé, pas le chemin, et il ne quitte pas votre PC. |
| Nouvelle version | `api.github.com`, toutes les 6 heures, à l'ouverture de Paramètres et quand vous cliquez sur « Vérifier les mises à jour ». Le zip vient de `github.com`, uniquement si vous cliquez sur « Mettre à jour ». N'envoie aucune de vos données ; GitHub voit votre adresse IP, comme tout site web. |
| Avertir vos IA | Désactivé par défaut ; s'active dans Paramètres › Intégrations. Ajoute des hooks dans `~/.claude/settings.json` ou `~/.gemini/config/hooks.json` (avec une copie `.aiquotabar.bak` au préalable), ou maintient `%APPDATA%\ai-quota-bar\ai-quotas.md` pour d'autres éditeurs, avec uniquement les pourcentages et heures de réinitialisation. Retiré à la désactivation, à la révocation ou à la désinstallation. |

La vérification de nouvelle version est la seule qui ne demande pas d'autorisation au lancement : elle est activée par défaut et se désactive dans Paramètres › Alertes.

Le format local d'Antigravity et la requête des limites Claude ne sont pas documentés : une mise à jour peut empêcher l'affichage de ces données.

## Si la session Claude expire

Sans session active, impossible de lire les limites. La carte et le menu contextuel affichent alors « Reconnecter » : en un clic, Claude Code envoie un message minimal qui renouvelle la session. Cela nécessite Claude Code installé, consomme très peu de quota et peut démarrer la fenêtre de 5 heures. Rien n'est envoyé sans votre clic. Si cela ne suffit pas, la connexion à Claude Code s'ouvre.

## Développement

Les instructions de compilation et de publication se trouvent dans la section [Development](../README.md#development) de la version anglaise.

## Crédits

Réalisé par [JordyJ0estar](https://github.com/JordyJ0estar). Issu du widget en C#, dans lequel GonzaloCaroK a créé le mode barre des tâches dont s'inspire le bandeau.

## Licence

Vous pouvez l'utiliser, le modifier et le partager gratuitement, mais pas le vendre, même modifié : [MIT avec Commons Clause](../LICENSE). Le porter dans un autre langage de programmation, à la main ou avec une IA, compte comme une version modifiée : les crédits doivent être conservés et la vente est interdite. Les noms et logos de Claude et de Gemini appartiennent à leurs propriétaires ; ce projet n'est affilié ni à Anthropic ni à Google.
