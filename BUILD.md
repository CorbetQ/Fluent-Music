# Compiler Fluent Music pour Windows 11

La compilation produit les modules de démonstration VST3 et CLAP dans leurs sous-dossiers de distribution, ainsi que `dist\Fluent-Music.exe` pour ARM64 et `dist\fluent-bridge.exe` pour x64. Un PC Windows 11 ARM64 suffit pour construire et essayer les deux programmes. Un poste Windows x64 équipé des outils de compilation croisée peut aussi produire les exécutables et les deux modules. Pour essayer le studio, utiliser Windows 11 ARM64.

## Préparer Windows

1. Dans Visual Studio Installer, installer Visual Studio ou les Build Tools avec la charge de travail **Développement Desktop en C++**. Vérifier la présence des outils MSVC pour **ARM64** et **x64**, ainsi que du SDK Windows 11.
2. Installer Rust stable avec [rustup](https://rustup.rs/) en choisissant la chaîne MSVC correspondant au PC de compilation. Ouvrir une nouvelle fenêtre PowerShell à la racine du dépôt, dans le dossier contenant `Cargo.toml`.
3. Ajouter les deux cibles à la chaîne Rust active. La dernière commande doit afficher les deux noms.

```powershell
rustup target add aarch64-pc-windows-msvc x86_64-pc-windows-msvc
rustup target list --installed
```

Le premier passage de Cargo nécessite une connexion si des dépendances de `Cargo.lock` manquent dans le cache. Pour afficher l’interface du studio, vérifier que le runtime Microsoft Edge WebView2 est installé sur le PC ARM64.

## Construire les deux exécutables

Fermer les éventuelles copies de Fluent Music et de la passerelle ouvertes depuis `dist`. Dans PowerShell, lancer le script depuis la racine du dépôt.

```powershell
.\tools\build.ps1
```

Le script compile le studio avec Cargo et les versions de dépendances verrouillées. Il compile séparément la passerelle x64 avec `rustc` et la bibliothèque standard. Les résultats intermédiaires vont dans `target`. Si les deux compilations réussissent, le script remplace les deux exécutables dans `dist` sans effacer les autres fichiers.

Si l’éditeur de liens signale une bibliothèque MSVC ou Windows manquante, vérifier les composants de Visual Studio pour la cible indiquée et le SDK. Reprendre dans une nouvelle fenêtre PowerShell ordinaire afin d’éviter les chemins de bibliothèques imposés par une invite configurée pour une seule architecture.

### Compilation manuelle

Si la configuration de PowerShell interdit les scripts locaux, exécuter les commandes suivantes une par une depuis la racine du dépôt. Arrêter à la première erreur pour éviter de recopier une ancienne version.

```powershell
cargo build --release --locked --target aarch64-pc-windows-msvc --bin fluent-music --target-dir target
New-Item -ItemType Directory -Path .\target\bridge-x64 -Force
rustc --edition 2021 -O --target x86_64-pc-windows-msvc src/bin/fluent-bridge.rs -o .\target\bridge-x64\fluent-bridge.exe
New-Item -ItemType Directory -Path .\dist -Force
Copy-Item -LiteralPath .\target\aarch64-pc-windows-msvc\release\fluent-music.exe -Destination .\dist\Fluent-Music.exe -Force
Copy-Item -LiteralPath .\target\bridge-x64\fluent-bridge.exe -Destination .\dist\fluent-bridge.exe -Force
New-Item -ItemType Directory -Path .\dist\VST3, .\dist\CLAP -Force
rustc --edition 2021 -O --target x86_64-pc-windows-msvc --crate-type cdylib tools/fixtures/vst3.rs -o ".\dist\VST3\Fluent Demo.vst3"
rustc --edition 2021 -O --target x86_64-pc-windows-msvc --crate-type cdylib tools/fixtures/clap.rs -o ".\dist\CLAP\Fluent Demo.clap"
```

## Vérifier la construction

L’option facultative **-Test** lance les tests Rust sur la cible par défaut de Cargo. Elle construit aussi deux DLL de test x64, vérifie les échanges en direct, le rendu WAV et l’autotest de la passerelle avant la copie dans **dist**.

```powershell
.\tools\build.ps1 -Test
```

Pour contrôler les fichiers déjà construits, lancer ces deux commandes sur Windows 11 ARM64.

```powershell
.\dist\fluent-bridge.exe --self-test
.\dist\Fluent-Music.exe
```

La passerelle doit afficher **OK x86_64 stereo f32**. Cet autotest vérifie le traitement d’un bloc stéréo en mémoire. Le studio doit ouvrir sa fenêtre principale.

Pour un essai manuel, appuyer sur F9 et sélectionner **Fluent Demo** en VST3 ou CLAP. Chaque module propose un instrument à notes et un effet de gain. Vérifier le retour des commandes de l’éditeur natif, le dosage, la modulation du gain dans le temps et le rendu WAV. Les sources de ces effets de contrôle se trouvent dans **tools\fixtures**.

Pour construire le paquet MSIX et son certificat public de test, suivre le [guide MSIX](INSTALL.md). Aucun certificat ni binaire compilé n’est nécessaire dans le dépôt Git.

### Test SoundFont facultatif

Le test `sf2_signal` est ignoré par défaut. Avec Python 3 et le lanceur Windows `py`, générer une petite banque de calibration dans `target\fixture.sf2`, puis exécuter ce test seul.

```powershell
py -3 .\tools\sf2_fixture.py
cargo test --release --locked --bin fluent-music sf2_signal -- --ignored
```

Le test vérifie qu’une note jouée avec cette banque produit des échantillons non nuls dans un WAV en mémoire. La compilation normale intègre la banque fournie dans `assets/Porcelaine.sf2` et ne nécessite pas Python.

### Vérification complète sur un PC Windows avec sortie audio

Après une construction avec **-Test**, exécuter ces commandes. Le test WASAPI joue une chaîne de trois modules avec le niveau principal à zéro pendant environ deux secondes. L’essai des éditeurs natifs emploie des fenêtres parentes masquées. Le rapport du studio contrôle aussi la grille rythmique, les raccourcis et les interactions du panneau Plugins sur un catalogue simulé.

```powershell
python -B tools/sf2_fixture.py
$env:FLUENT_TEST_BRIDGE = (Resolve-Path .\dist\fluent-bridge.exe).Path
cargo test --release --locked -- --include-ignored --nocapture
Start-Process -FilePath .\dist\Fluent-Music.exe -WindowStyle Hidden -ArgumentList '--check','target\check.json' -Wait
Get-Content -LiteralPath .\target\check.json
```

## Archive portable

Après compilation, exécuter la commande suivante depuis la racine du projet avec Python 3.

```powershell
python -B .\tools\package.py
```

Le script contrôle les architectures du studio ARM64 et de la passerelle x64, crée le ZIP dans `dist` avec les sources, la documentation et les licences, puis vérifie chaque fichier par relecture.
