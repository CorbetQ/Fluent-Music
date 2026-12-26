# Fluent Music · préversion 0.2.0

Fluent Music est un studio de composition libre pour Windows 11 ARM64. Il permet de créer un motif, de jouer les instruments au clavier du PC, d’enregistrer les notes, d’éditer les pistes et d’exporter le résultat. Cette préversion ajoute un emplacement d’effet VST3 ou CLAP x64 sur la sortie principale.

## Ouvrir le studio

Depuis le dépôt des sources, suivre le [guide de compilation](BUILD.md). Avec l’archive portable, extraire le dossier puis lancer **Fluent-Music.exe**. Conserver **fluent-bridge.exe** à côté du studio pour utiliser les effets. Pour le paquet MSIX signé en développement, suivre le [guide d’installation](INSTALL.md). Le studio utilise la sortie audio Windows par défaut et le composant Microsoft Edge WebView2 Runtime. Aucun clavier MIDI, compte ou téléchargement de sons n’est nécessaire pour le premier essai.

## Premier morceau

1. Appuyer sur **Espace** pour écouter la grille rythmique d’essai. Cliquer sur les pas dans **Rythme** pour ajouter ou retirer des frappes. Le bouton **Nouveau** crée un projet de sept pistes vides.
2. Sélectionner une mesure de la piste **Piano électrique**. Cliquer et glisser sur le piano roll pour dessiner une note. Glisser le bord droit pour changer sa durée. Régler la vélocité en bas de l’éditeur. Un clic droit retire la note.
3. Pour jouer en direct, utiliser les touches **A Z E R T Y U I** sur un clavier AZERTY ou les positions **Q W E R T Y U I** sur un QWERTY. Les touches de la rangée de chiffres au-dessus donnent accès aux touches noires. **Ctrl + R** active ou arrête la capture des notes sur la piste sélectionnée. L’enregistrement concerne ici les touches jouées, pas le microphone.
4. Dans la bibliothèque, le triangle écoute un son. Le nom l’affecte à la piste. **Porcelaine** charge la banque SF2 incluse avec les sons Piano Lune, Basse Ronde, Nappe Aurore et Cristal. L’icône de dossier permet d’ouvrir une banque personnelle.
5. Ouvrir **Console** avec **F8**. Régler les niveaux et les panoramiques. **M** coupe une piste, **S** l’écoute en solo.
6. Utiliser **Ctrl + S** pour conserver le projet au format `.fluent`. **Exporter WAV** crée un mixage stéréo PCM 16 bits à 48 kHz. **MIDI** écrit les événements de notes dans un fichier `.mid`.

## Utiliser un effet VST3 ou CLAP

1. Sur la ligne **Sortie principale**, cliquer sur **FX** ou appuyer sur **F9**. Choisir **Charger un effet**. Un plugin peut exécuter du code avec les droits du compte Windows. N’ouvrir que des fichiers de confiance.
2. Sélectionner un module Windows x64 au format **.clap** ou **.vst3**. Si le VST3 est un dossier, ouvrir le sous-dossier **Contents\x86_64-win** et sélectionner le fichier interne.
3. Cliquer sur **Lecture**. Comparer les versions avec et sans effet à l’aide du bouton **Désactiver**, puis ajuster le dosage de 0 à 100 %. **Retirer** libère le module. **Échap** ferme le panneau.
4. **Exporter WAV** applique le même dosage avec une instance neuve de l’effet. Le rendu se fait en arrière-plan. En cas d’échec, le studio préserve le fichier précédent.
5. Le projet conserve le nom du module, son fichier sans chemin, son dosage et son activation. Pour éviter l’exécution automatique de code à l’ouverture, utiliser **F9 → Relier le fichier**. Tant qu’un effet actif manque, la lecture reste possible et l’export WAV demande de le relier ou de le désactiver.

La passerelle prend en charge le premier effet compatible d’un module, avec une entrée et une sortie stéréo en virgule flottante 32 bits à 48 kHz. Elle emploie les réglages par défaut. L’éditeur du plugin, ses paramètres internes, les instruments recevant des notes, les entrées auxiliaires, les chaînes d’effets et la compensation de latence propre aux plugins restent à développer.

Le traitement s’effectue dans un processus x64 distinct. Pendant la lecture, les échanges utilisent des blocs de 256 trames et ajoutent un délai fixe de 1 024 trames, environ 21,3 ms, tant que l’effet est chargé. Si un bloc arrive trop tard, le studio joue le bloc original correspondant. Le compteur du panneau FX permet de repérer ces retards. Le rendu WAV attend chaque bloc et ne rajoute pas ce délai.

## Repères

| Commande | Fonction |
| --- | --- |
| F6 / F7 / F8 | Rythme, piano roll, console |
| F9 | Effet de la sortie principale |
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
- Les tests automatisés emploient deux plugins de contrôle compilés à partir des sources du dépôt. La compatibilité avec les effets d’éditeurs tiers doit être vérifiée pour chaque module.
- Le MSIX porte une signature de développement autosignée. Les exécutables portables ne sont pas signés individuellement. Conserver des copies des projets importants.

## Code et vérifications

Le moteur audio, la lecture SF2, la gestion des fichiers et la fenêtre Windows sont en Rust. L’interface HTML, CSS et JavaScript est embarquée dans l’exécutable et affichée par WebView2. Elle communique avec Rust par messages locaux. La sortie WASAPI partagée est indépendante du rafraîchissement de la fenêtre.

Les [instructions de compilation](BUILD.md) détaillent les cibles ARM64 et x64, les tests et la génération de la banque de calibration. Le bouton **Diagnostic x64** vérifie 100 blocs stéréo de 128 trames. La durée mesurée concerne exclusivement les échanges entre processus.

Les sources de cette version se trouvent dans le dossier du projet et dans l’archive portable, sous `sources`. Le code propre à Fluent Music est sous [MPL 2.0](LICENSE). La banque de timbres synthétiques originale `assets/Porcelaine.sf2` est reproductible avec `python tools/make_bank.py`. Les autres composants conservent leurs [licences respectives](THIRD_PARTY_NOTICES.md).
