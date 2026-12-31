# Fluent Music 0.4.0 · Mentions des composants tiers

La passerelle contient des adaptateurs Rust pour les interfaces [VST 3](https://github.com/steinbergmedia/vst3_pluginterfaces) et [CLAP](https://github.com/free-audio/clap). Les deux modules de démonstration sont fournis avec leurs sources dans le projet. Aucun plugin d’éditeur tiers n’est inclus.

Cette préversion locale réunit le studio Windows ARM64 et la passerelle x64. La [licence MPL 2.0](LICENSE) couvre le code propre à Fluent Music. Les composants tiers conservent leurs licences respectives.

## Formats audio

La passerelle x64 charge dynamiquement la bibliothèque [libsndfile 1.2.2](https://github.com/libsndfile/libsndfile/releases/tag/1.2.2) pour l’import et l’export. Les mentions, les licences et les liens vers les sources sont regroupés dans [CODECS.txt](CODECS.txt). La DLL est récupérée par le script de construction pour l’essai local. Le dépôt Git contient uniquement les sources des adaptateurs et les notices. Avant toute redistribution publique des binaires, vérifier la disponibilité des sources correspondantes de tous les composants. FFmpeg intervient uniquement dans les tests indépendants.

## Dépendances Rust

Le tableau recense les 29 entrées tierces du fichier `Cargo.lock`, y compris les outils de compilation et les deux versions de `syn`. Les paquets à double licence sont utilisés sous l’option MIT. Les données de `unicode-ident` relèvent aussi de la licence Unicode reproduite plus bas.

| Projet | Paquets et versions | Licence retenue |
| --- | --- | --- |
| [RustySynth](https://github.com/sinshu/rustysynth/blob/8cc11fc0b10422adb54107757f100d3d6ae0ef96/LICENSE.txt) | `rustysynth 1.3.6` | MIT |
| [Serde](https://github.com/serde-rs/serde) et [Serde JSON](https://github.com/serde-rs/json) | `serde 1.0.230`, `serde_core 1.0.230`, `serde_derive 1.0.230`, `serde_json 1.0.157` | MIT |
| [memchr](https://github.com/BurntSushi/memchr) | `memchr 2.8.4` | MIT |
| [itoa](https://github.com/dtolnay/itoa) et [zmij](https://github.com/dtolnay/zmij) | `itoa 1.0.19`, `zmij 1.0.23` | MIT |
| [thiserror](https://github.com/dtolnay/thiserror) | `thiserror 2.0.24`, `thiserror-impl 2.0.24` | MIT |
| [proc-macro2](https://github.com/dtolnay/proc-macro2), [quote](https://github.com/dtolnay/quote) et [syn](https://github.com/dtolnay/syn) | `proc-macro2 1.0.112`, `quote 1.0.47`, `syn 2.0.119`, `syn 3.0.10` | MIT |
| [unicode-ident](https://github.com/dtolnay/unicode-ident) | `unicode-ident 1.0.27` | MIT et Unicode-3.0 |
| [webview2-rs](https://github.com/wravery/webview2-rs/blob/edc2caf886175ccaebe86078c9cfe1ae2a187328/LICENSE) et [macros](https://github.com/wravery/webview2-rs/blob/dffa41a8a46d3f5565eefbff2de57d38d399f158/LICENSE) | `webview2-com 0.39.1`, `webview2-com-macros 0.8.1`, `webview2-com-sys 0.39.1` | MIT pour le code Rust |
| [windows-rs](https://github.com/microsoft/windows-rs) | `windows 0.62.2`, `windows-collections 0.3.2`, `windows-core 0.62.2`, `windows-future 0.3.2`, `windows-implement 0.60.2`, `windows-interface 0.59.3` | MIT |
| [windows-rs](https://github.com/microsoft/windows-rs) | `windows-link 0.2.1`, `windows-numerics 0.3.1`, `windows-result 0.4.1`, `windows-strings 0.5.1`, `windows-threading 0.2.1` | MIT |

La passerelle est compilée directement avec la bibliothèque standard Rust. La [licence MIT du projet Rust](https://github.com/rust-lang/rust/blob/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/LICENSE-MIT) correspond à la chaîne Rust 1.101.0 utilisée pour cette construction locale.

### Mentions associées à la licence MIT

- MeltySynth — Copyright (C) 2021 Nobuaki Tanaka
- RustySynth — Copyright (C) 2022 Nobuaki Tanaka
- memchr — Copyright (c) 2015 Andrew Gallant
- webview2-rs — Copyright (c) 2021 Bill Avery
- windows-rs — Copyright (c) Microsoft Corporation.
- Rust — Copyright (c) The Rust Project Contributors

Le texte commun aux licences MIT des composants ci-dessus est reproduit une seule fois.

```text
MIT License

Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
```

### Données Unicode de unicode-ident

```text
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 1991-2023 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.
```

## Microsoft Edge WebView2

**Chargeur intégré au studio.** La cible MSVC lie `WebView2LoaderStatic.lib` fourni par `webview2-com-sys`. Le [générateur de cette version](https://github.com/wravery/webview2-rs/blob/edc2caf886175ccaebe86078c9cfe1ae2a187328/crates/update-bindings/src/main.rs) utilise le SDK Microsoft.Web.WebView2 1.0.3800.47. Les [conditions du SDK Microsoft](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47/License) sont reproduites ci-dessous.

```text
Copyright (C) Microsoft Corporation. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

* Redistributions of source code must retain the above copyright notice,
this list of conditions and the following disclaimer.

* Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

* The name of Microsoft Corporation, or the names of its contributors
may not be used to endorse or promote products derived from this software
without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS
IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER
OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

**Environnement d’exécution.** Fluent Music utilise le [runtime Microsoft Edge WebView2 installé sur le PC](https://learn.microsoft.com/fr-fr/microsoft-edge/webview2/concepts/distribution). Cette préversion ne contient ni le runtime ni son installateur.

## Portée de cet inventaire

Les banques SoundFont chargées par le musicien restent soumises aux conditions fixées par leurs fournisseurs. Avant toute diffusion publique, vérifier les fichiers réellement livrés, les composants intégrés par la chaîne de compilation Rust et MSVC, ainsi que les licences de chaque banque éventuellement ajoutée au paquet.
