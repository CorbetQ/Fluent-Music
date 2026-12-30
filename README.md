# Fluent Music · préversion 0.3.0

Fluent Music est un studio de composition libre pour Windows 11 ARM64. Il permet de créer un motif, de jouer les instruments au clavier du PC, d’enregistrer les notes, d’éditer les pistes et d’exporter le résultat. La version 0.3.0 accueille les instruments et effets VST3 et CLAP x64 sur les pistes, ainsi que les effets de sortie. Deux modules de démonstration sont inclus.

## Ouvrir le studio

Depuis le dépôt des sources, suivre le [guide de compilation](BUILD.md). Avec l’archive portable, extraire le dossier puis lancer **Fluent-Music.exe**. Garder **fluent-bridge.exe** et les dossiers **VST3** et **CLAP** à côté du studio. Pour le paquet MSIX signé en développement, suivre le [guide d’installation](INSTALL.md). Le studio utilise la sortie audio Windows par défaut et le composant Microsoft Edge WebView2 Runtime. Aucun clavier MIDI, compte ou téléchargement de sons n’est nécessaire pour le premier essai.

## Premier morceau

1. Appuyer sur **Espace** pour écouter la grille rythmique d’essai. Cliquer sur les pas dans **Rythme** pour ajouter ou retirer des frappes. Le bouton **Nouveau** crée un projet de sept pistes vides.
2. Sélectionner une mesure de la piste **Piano électrique**. Cliquer et glisser sur le piano roll pour dessiner une note. Glisser le bord droit pour changer sa durée. Régler la vélocité en bas de l’éditeur. Un clic droit retire la note.
3. Pour jouer en direct, utiliser les touches **A Z E R T Y U I** sur un clavier AZERTY ou les positions **Q W E R T Y U I** sur un QWERTY. Les touches de la rangée de chiffres au-dessus donnent accès aux touches noires. **Ctrl + R** active ou arrête la capture des notes sur la piste sélectionnée. L’enregistrement concerne ici les touches jouées, pas le microphone.
4. Dans la bibliothèque, le triangle écoute un son. Le nom l’affecte à la piste. **Porcelaine** charge la banque SF2 incluse avec les sons Piano Lune, Basse Ronde, Nappe Aurore et Cristal. L’icône de dossier permet d’ouvrir une banque personnelle.
5. Ouvrir **Console** avec **F8**. Régler les niveaux et les panoramiques. **M** coupe une piste, **S** l’écoute en solo.
6. Utiliser **Ctrl + S** pour conserver le projet au format `.fluent`. **Exporter WAV** crée un mixage stéréo PCM 16 bits à 48 kHz. **MIDI** écrit les événements de notes dans un fichier `.mid`.

## Essayer les plugins

1. Sélectionner la piste **Piano électrique** et ouvrir **Plugins** avec **F9**. Les dossiers Windows de plugins sont indexés en arrière-plan. **Ctrl + F** place le curseur dans la recherche. Les filtres séparent les deux formats.
2. Choisir **Fluent Demo** au format CLAP ou VST3, puis **Instrument** et **Ajouter l’instrument**. Fermer avec **Échap** et jouer au clavier du PC ou dans le piano roll. Les notes MIDI importées peuvent également piloter cet instrument.
3. Revenir dans **F9**. Ajouter cette fois **Fluent Demo** en mode **Effet**. À 100 % de dosage, son gain par défaut divise l’amplitude par deux. **Éditeur** ouvre le panneau natif du plugin si le module expose une vue Win32 intégrable.
4. Essayer plusieurs effets et les déplacer avec **Alt + ↑** ou **Alt + ↓**. L’instrument reste en tête. **Maj + F9** ouvre la chaîne de sortie principale. La limite est de 16 modules au total, avec un instrument par piste.
5. Pour automatiser le gain, choisir le paramètre **Gain** et ajouter deux points, par exemple 25 % au premier pas de la mesure 1 et 90 % au premier pas de la mesure 3. Faire glisser les points ou saisir les coordonnées. L’interpolation est linéaire et la courbe prend le dessus sur la valeur fixe. La supprimer rétablit le réglage manuel.
6. **Ctrl + S** conserve l’ordre, les paramètres exposés, le dosage, l’activation et les courbes. En rouvrant le projet, sélectionner le fichier correspondant dans la bibliothèque puis **Relier la sélection** pour chaque module. Un projet ne peut pas exécuter automatiquement un plugin. Les anciens projets 0.1 et 0.2 restent lisibles. Garder une copie pour les rouvrir dans les anciennes versions.
7. **Exporter WAV** utilise des instances séparées et applique les chaînes et l’automatisation. Si un module actif manque, le relier ou le désactiver. En cas d’interruption le fichier précédent reste intact.

### Découverte et compatibilité

Le catalogue détecte les fichiers Windows x64 dans les dossiers VST3 et CLAP de l’application, les emplacements communs de Windows et ceux du compte Windows, ainsi que dans les chemins de la variable CLAP_PATH. Ces emplacements suivent les indications de [Steinberg](https://steinbergmedia.github.io/vst3_dev_portal/pages/Technical%2BDocumentation/Locations%2BFormat/Plugin%2BLocations.html) et de [CLAP](https://github.com/free-audio/clap/blob/main/include/clap/entry.h). Le bouton d’actualisation relance l’indexation. Pour les autres emplacements, utiliser **Choisir un fichier**. Dans un dossier VST3, sélectionner le fichier interne dans **Contents\x86_64-win**.

L’index lit les en-têtes des fichiers et ne charge aucun code. La compatibilité et le type de module sont vérifiés au chargement. N’utiliser que des modules de confiance. Chaque instance s’exécute dans son propre processus x64, avec les droits du compte Windows.

La passerelle choisit la première classe compatible du type demandé. Les effets ont une entrée et une sortie stéréo, les instruments une sortie stéréo. Les notes et vélocités sont transmises avec leur décalage temporel. Le traitement utilise des échantillons flottants 32 bits à 48 kHz. Les réglages exposés à l’hôte sont limités à 256 par instance. Les états internes opaques, les fichiers de presets propriétaires, les entrées auxiliaires et la compensation de latence interne des modules restent hors périmètre.

La lecture utilise des blocs de 128 trames, avec un tampon commun de 512 trames, soit 10,7 ms à 48 kHz. Ce chiffre exclut la sortie Windows, le matériel et la latence propre des plugins. Un retard déclenche la lecture du signal d’origine du même bloc. Le compteur figure dans la fenêtre Plugins. Le rendu WAV hors ligne attend le résultat, sans ce tampon. Les courbes sont évaluées en début de bloc.

## Repères

| Commande | Fonction |
| --- | --- |
| F6 / F7 / F8 | Rythme, piano roll, console |
| F9 / Maj + F9 | Plugins de la piste active / de la sortie principale |
| Ctrl + F / Alt + ↑ ou ↓ | Rechercher dans les plugins / déplacer l’effet sélectionné |
| Flèches dans la grille, Entrée | Naviguer et saisir une note |
| Ctrl + C / V / D | Copier, coller ou dupliquer la mesure de la piste sélectionnée |
| Ctrl + Z / Y | Annuler ou rétablir les modifications du projet |
| F2 | Renommer la piste |
| Ctrl + N / O / S | Nouveau projet, ouvrir, enregistrer |
| Ctrl avec +, − ou 0 | Adapter le zoom ou revenir à la taille initiale |
| Barre entre les deux panneaux | Modifier la hauteur de l’éditeur à la souris ou avec les flèches |

## Limites de cette préversion

- Le projet utilise une signature 4/4 à tempo fixe, 30 à 300 BPM, une grille au seizième, 64 mesures et 32 pistes au maximum.
- L’import MIDI ouvre un nouveau projet. Il accepte les fichiers standard de types 0 et 1 à tempo fixe, quantifie les événements et attribue des sons internes approximatifs. L’export de type 1 conserve les notes. Pour retrouver les réglages du studio, enregistrer aussi le projet.
- Les pistes SoundFont partagent un préréglage. Le projet retient le nom de la banque, le numéro de banque et le programme. La banque intégrée se recharge automatiquement. Pour une banque personnelle, rouvrir le fichier d’origine avec l’icône de dossier. Les banques personnelles sont limitées à 256 Mio dans cette version.
- Le MIDI matériel et MIDI 2.0, l’enregistrement audio multipiste, les fenêtres détachables, les outils de mastering, la bibliothèque complète et les autres formats audio restent à développer. La validation avec le Narrateur reste à faire.
- Les tests automatisés emploient deux plugins de contrôle compilés à partir des sources du dépôt. La compatibilité avec les modules d’éditeurs tiers doit être vérifiée pour chaque module.
- Le MSIX porte une signature de développement autosignée. Les exécutables portables ne sont pas signés individuellement. Conserver des copies des projets importants.

## Code et vérifications

Le moteur audio, la lecture SF2, la gestion des fichiers et la fenêtre Windows sont en Rust. L’interface HTML, CSS et JavaScript est embarquée dans l’exécutable et affichée par WebView2. Elle communique avec Rust par messages locaux. La sortie WASAPI partagée est indépendante du rafraîchissement de la fenêtre.

Les [instructions de compilation](BUILD.md) détaillent les cibles ARM64 et x64, les tests et la génération de la banque de calibration. Le bouton **Diagnostic x64** vérifie 100 blocs stéréo de 128 trames. La durée mesurée concerne exclusivement les échanges entre processus.

Les sources de cette version se trouvent dans le dossier du projet et dans l’archive portable, sous `sources`. Le code propre à Fluent Music est sous [MPL 2.0](LICENSE). La banque de timbres synthétiques originale `assets/Porcelaine.sf2` est reproductible avec `python tools/make_bank.py`. Les autres composants conservent leurs [licences respectives](THIRD_PARTY_NOTICES.md).
