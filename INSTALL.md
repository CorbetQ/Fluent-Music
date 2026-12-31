# Installer Fluent Music sur Windows 11 ARM64

Pour essayer le studio sans modifier la confiance de Windows, extraire l’archive portable et lancer **Fluent-Music.exe**. Garder **fluent-bridge.exe**, **sndfile.dll**, **CODECS.txt**, **CLAP** et **VST3** dans le même dossier. Le studio utilise [Microsoft Edge WebView2 Runtime](https://learn.microsoft.com/fr-fr/microsoft-edge/webview2/concepts/distribution), installé séparément sur le PC.

## Installation locale avec le paquet MSIX

Le paquet de développement **0.4.0.0** ajoute Fluent Music au menu Démarrer. Il contient le studio ARM64, la passerelle x64, les codecs audio et deux modules de démonstration VST3 et CLAP. Le studio s’exécute avec les droits du compte qui le lance. Le paquet porte une signature autosignée, sans certification publique de l’identité de l’éditeur.

| Fichier | Rôle |
| --- | --- |
| `Fluent-Music-0.4.0.0-Windows-ARM64.msix` | Paquet signé pour Windows 11 ARM64 |
| `Fluent-Music-0.4.0.0-Windows-ARM64.cer` | Certificat public du même paquet, sans clé privée |

### Contrôler la provenance

Utiliser une paire de fichiers produite localement ou reçue d’une source de confiance. Pour des fichiers reçus, comparer **les deux empreintes SHA-256** à celles obtenues par un canal fiable et indépendant. Un certificat livré à côté d’un fichier inconnu ne suffit pas à en garantir l’origine. En cas de doute, interrompre l’installation.

Dans PowerShell, depuis le dossier contenant les deux fichiers, afficher les empreintes avec cette commande.

```powershell
Get-FileHash -Algorithm SHA256 -LiteralPath .\Fluent-Music-0.4.0.0-Windows-ARM64.msix, .\Fluent-Music-0.4.0.0-Windows-ARM64.cer | Format-List Path, Hash
```

### Installer sur un PC de test

Ces étapes manuelles nécessitent l’accord de l’administrateur du PC. L’approbation du certificat modifie la confiance de l’ordinateur pour tous ses utilisateurs. Le script de construction n’effectue aucune de ces étapes.

1. Une fois la provenance vérifiée, ouvrir le fichier `.cer`. Vérifier le nom **Fluent Music Development** et la période de validité.
2. Choisir **Installer le certificat**, puis **Ordinateur local**. Sélectionner explicitement **Placer tous les certificats dans le magasin suivant**, puis **Personnes approuvées** (`TrustedPeople`). Ne pas choisir le magasin des autorités racines. Voir les [consignes Microsoft sur les certificats de test](https://learn.microsoft.com/fr-fr/windows/msix/app-installer/troubleshoot-appinstaller-issues).
3. Ouvrir le fichier `.msix` avec le Programme d’installation d’application de Windows. Vérifier le nom et la version, puis choisir **Installer**. Si Windows refuse le paquet, vérifier la paire de fichiers et les règles de l’ordinateur. Ne pas désactiver les protections de Windows.
4. Lancer **Fluent Music** depuis Démarrer. Créer un projet, enregistrer une note, rouvrir le projet et exporter un WAV. Vérifier aussi la passerelle x64 depuis le studio.

Pour retirer cette version, sauvegarder les projets puis désinstaller Fluent Music dans **Paramètres → Applications → Applications installées**. La désinstallation du studio ne retire pas le certificat importé manuellement. Après les essais, l’administrateur peut ouvrir `certlm.msc`, retrouver le certificat dans **Personnes approuvées → Certificats** et supprimer uniquement celui dont l’empreinte correspond au fichier `.cer` conservé.

## Construire et vérifier le MSIX

Sur Windows, préparer les exécutables, les codecs et les deux modules de `dist` selon [BUILD.md](BUILD.md). Utiliser PowerShell 7.4 ou ultérieur et le SDK Windows 11 avec [MakeAppx](https://learn.microsoft.com/fr-fr/windows/msix/package/create-app-package-with-makeappx-tool) et [SignTool](https://learn.microsoft.com/fr-fr/windows/msix/package/sign-app-package-using-signtool). Exécuter les commandes depuis la racine des sources.

Pour un essai isolé dans `target\msix\test`, sans remplacer les fichiers de `dist`, lancer les deux commandes suivantes.

```powershell
pwsh -NoProfile -File .\tools\msix.ps1 -TestBuild
pwsh -NoProfile -File .\tools\msix.ps1 -TestBuild -VerifyOnly
```

Pour produire le paquet et son certificat public dans `dist`, puis les contrôler à nouveau sans les modifier, utiliser ces commandes.

```powershell
pwsh -NoProfile -File .\tools\msix.ps1
pwsh -NoProfile -File .\tools\msix.ps1 -VerifyOnly
```

**Chaque construction génère une nouvelle paire de clés.** Le certificat de signature est valable six mois. La clé privée passe par un PFX chiffré, placé dans le dossier temporaire local hors du dépôt et de OneDrive, puis supprimé après signature. Conserver ensemble le MSIX, son certificat public et leurs empreintes. Pour un nouvel essai du même numéro de version, désinstaller d’abord la version précédente et contrôler le nouveau certificat.

Le contrôle vérifie les architectures des exécutables, la signature CMS, le certificat public, les métadonnées signées et les blocs des douze fichiers emballés. Il compare aussi chaque fichier aux sources et aux binaires locaux. Si ces derniers ont changé, utiliser la révision et les exécutables exacts ayant servi à la construction.

L’option `-VerifyOnly` ne confère aucune confiance au certificat et n’installe rien. Tant que Windows ne reconnaît pas le certificat de test, son contrôle de confiance peut signaler une racine non approuvée. Un contrôle d’intégrité réussi ne remplace ni l’essai d’installation ni une signature adaptée à une diffusion publique.
