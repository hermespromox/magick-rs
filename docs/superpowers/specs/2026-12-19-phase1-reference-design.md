# magick-rs — Phase 1 : référentiel de compatibilité et harnais différentiel

**Date :** 2026-12-19
**Statut :** proposition, soumise à revue
**Portée :** Phase 1 du programme de réécriture intégrale d'ImageMagick en Rust.
**Dépôt :** `hermespromox/magick-rs` (public), licence `MIT OR Apache-2.0`.

## 1. Brief validé

Objectif final : **remplacement intégral d'ImageMagick 7** en Rust (CLI `magick`,
bibliothèques, ABI MagickCore/MagickWand, distribution), sans réduction de périmètre.

Ordre d'exécution décidé :

1. **Phase 1 — Référentiel de compatibilité et tests** (ce spec)
2. **Phase 2 — Socle et tranche verticale** : décodage PNG/JPEG → représentation
   interne → opération → encodage → comparaison différentielle
3. **Phase 3 — Prototype API/ABI** (MagickCore + MagickWand), en chevauchement
4. Formats et opérations, progressivement et en parallèle
5. CLI et delegates
6. Finalisation de la compatibilité API/ABI
7. Distribution

Transversaux dès le premier commit : sécurité, fuzzing, benchmarks.

Principes non négociables :

- Pas de réduction du périmètre final. La tranche verticale est une méthode de
  validation architecturale, pas un MVP.
- Aucune fonctionnalité n'est déclarée « compatible » sans validation
  différentielle contre la référence.
- Réutilisation des crates Rust matures quand elles le justifient ; licences
  permissives privilégiées ; licences et mentions de copyright des composants
  portés d'ImageMagick ou d'ailleurs respectées.
- Le projet est **indépendant d'ImageMagick** (projet non officiel, sans
  affiliation) ; mention explicite dans le README et les docs.
- ImageMagick n'est utilisé que comme **référence de test**, strictement séparé
  du moteur Rust (aucun code IM dans le produit, aucun lien dynamique).
- Le modèle interne (Phase 2) doit anticiper dès sa conception : multicanaux,
  séquences animées, CMYK, HDRI, profondeurs de couleur, métadonnées, images
  plus grandes que la RAM.

## 2. Convention de référence (Pin)

La référence est **ImageMagick 7.1.2-38**, commit
`66f4398441a0cdc08324962a98b0c472f7df0cee` (tag annoté
`2edec0e20d6cb891cd0daee054ac5a985b807af2`).

Toute référence à « la référence » dans ce dépôt désigne cette version, sauf
mention contraire. Une mise à jour de référence est un changement explicite
(commit dédié, mise à jour de `reference/pin.toml`, régénération de
l'inventaire, réactivation des fixtures de divergence).

### 2.1 Contenu du pin (`reference/pin.toml`)

- dépôt upstream, tag, SHA du commit, SHA du tag annoté ;
- version d'ImageMagick et réglages de compilation :
  - `--disable-shared` non : builds partagés Q8, Q16, Q16-HDRI **séparés**
    (voir 2.3) ;
  - flags complets (`configure` command line) ;
  - liste des delegates activés (freetype, lcms, libpng, libjpeg-turbo, libtiff,
    libwebp, ghostscript, etc. — la liste exacte est produite par
    `magick -version` et gelée) ;
  - versions des bibliothèques système épinglées par les images OCI ;
- image OCI de référence : Dockerfile + digest résolu ;
- hash des artefacts (inventaire, corpus, sorties de référence).

### 2.2 Séparation référence / moteur

- `docker/` ne contient que des recettes de test. Le workspace Rust ne dépend
  d'aucune bibliothèque IM, ni en build ni en runtime.
- Les tests différentiels lancent la référence **hors process** (conteneur ou
  binaire préfixé) et comparent des sorties sérialisées ; le moteur Rust ne
  peut pas lier ou charger `libMagickCore`.
- Les fixtures de référence (images de sortie IM) sont des données de test
  committées ou régénérables par script, jamais du code upstream.

### 2.3 Matrice de configurations

Obligatoire dès la Phase 1 : **Q8**, **Q16**, **Q16-HDRI**.

- Chaque configuration est une image OCI distincte (ou un binaire distinct dans
  une image multi-étages), taguée par configuration.
- Chaque fixture de référence est associée à sa configuration ; une divergence
  n'est valable que pour la configuration concernée.
- La configuration par défaut de comparaison est **Q16** ; Q8 et Q16-HDRI ont
  leurs propres suites.
- Q16-HDRI impose des tolérances de comparaison distinctes (valeurs flottantes
  hors [0,1]) — à fixer en Phase 2, mais le harnais doit savoir comparer des
  rasters flottants dès maintenant.

## 3. Inventaire automatique

L'inventaire est **généré**, jamais tapé à la main, et versionné en JSON :

- `inventory/commands.json` — commandes/options CLI (`--help`, sources
  `MagickWand/magick-cli.c`, `coders/`, `magick/command.c`) ;
- `inventory/options.json` — options et syntaxes d'arguments ;
- `inventory/formats.json` — coders, formats, lectures/écritures, extensions ;
- `inventory/symbols.json` — symboles exportés des bibliothèques
  (`nm -D` sur les `.so` Q8/Q16/Q16-HDRI) ;
- `inventory/structs.json` et `inventory/enums.json` — structures, unions,
  enums publics extraits **via l'AST Clang** (`clang -Xclang -ast-dump=json`)
  et les layouts (`clang -Xclang -fdump-record-layouts`), tailles, alignements
  et offsets par architecture — aucun parsing textuel de headers ;
- `inventory/coverage.json` — matrice fonctionnalité × statut
  (`non_implémenté` / `partiel` / `diff-validé`) ; seule une entrée
  `diff-validé` porte une référence de fixture(s) de test.

Chaque fichier porte en en-tête la provenance : version de référence, SHA,
configuration(s), commande de régénération.

Les données sont **référencées**, pas des copies intégrales des sources IM :
l'inventaire committé est une description (noms, signatures, tailles) sous
licence du projet ; les documents de licence IM restent dans `reference/` et les
mentions de copyright upstream sont conservées.

## 4. Corpus de référence

Objectif : corpus **reproductible** et **légalement committable**.

- Générateur déterministe (`harness/corpus/gen.py` ou Rust) produisant des
  images synthétiques couvrant :
  - profondeurs 1/8/16/32-bit, entier/float (Q8, Q16, Q16-HDRI) ;
  - canaux : Gray, GrayAlpha, RGB, RGBA, CMYK, CMYKA, Lab, XYZ, HSB, YCbCr,
    avec/sans alpha ;
  - PNG, JPEG (qualités, progressive, sous-échantillonnage 4:2:0/4:2:2/4:4:4,
    EXIF/ICC), GIF (animé, palette partielle, transparence), TIFF
    (lzw/deflate/none, tiled), WebP (lossy/lossless/animé), BMP, PNM
    (P1–P6, PAM), et plus tard formats exotiques ;
  - cas limites : 0×0/rejet, 1×1, très large/bas, image > RAM (à venir),
    métadonnées (EXIF/XMP/ICC/IPTC), orientation EXIF, profils couleur.
- Les images d'**entrée** sont générées par script (petites, déterministes) ;
  les **sorties** de référence sont produites par chaque configuration IM et
  hachées.
- Corpus scindé : `corpus/synthetic/` (committé ou généré à la demande) et
  `corpus/real/` (images réelles uniquement si licence explicite + provenance
  documentée ; sinon jamais committées).
- Chaque entrée du corpus a un identifiant stable (`<nom>@<hash-input>`), des
  attributs (dimensions, format, espace, profondeur, config IM).

### Limitation de la référence : WebP animé

La référence épinglée ImageMagick 7.1.2-38 ne dispose pas de writer WebP animé :
une sortie multi-images WebP est écrite en fichiers séparés, et son reader
rejette un fichier WebP animé (`data encoding scheme is not supported`). Pour
les entrées `webp-anim@*`, les frames sont donc réellement encodées par la
référence épinglée (une frame par fichier, pour chacune des configurations
q8/q16/q16-hdri), puis le conteneur RIFF animé (`VP8X`/`ANIM`/`ANMF`) est muxé
par `corpus-gen mux-webp`. La provenance de ces entrées est qualifiée en
conséquence (`source` : `derived-by-reference 7.1.2-38 (frames); container
muxed by corpus-gen`). La Phase 2 n'aura pas d'oracle de référence pour décoder
`webp-anim` et devra documenter une source alternative (outil ou bibliothèque
externe épinglée) pour la comparaison différentielle de ce format.

## 5. Harnais de tests différentiels

### 5.1 Modèle

Un **cas** = `(entrée, opérations CLI IM, config IM)` → sortie attendue.
Chaque cas est exécutable contre deux « moteurs » :

- `ref` : conteneur IM épinglé (Q8/Q16/Q16-HDRI) ;
- `cand` : binaire/crate Rust candidat (ou stub pour la Phase 1).

Un **comparateur** décide de l'équivalence selon une politique par type :

- `pixels_exact` — égalité octet à octet du raster (pas de métadonnées) ;
- `pixels_tol` — tolérance par canal absolue relative à la profondeur (définie
  par config ; Q8/Q16 : exact par défaut, tolérance seulement si documentée) ;
- `metadata` — comparaison normalisée des clés métadonnées (EXIF/IPTC/XMP/ICC)
  avec exceptions explicites ;
- `process` — exit code, streams stdout/stderr normalisés (chemins, versions,
  durées masquées), présence de fichiers de sortie ;
- `structured` — JSON sérialisé (ex. `identify -verbose`/`-format %[fx:...]`)
  comparé avec clés exclues documentées.

Le résultat d'un cas est `pass`, `divergence`, `unsupported` ou `error-harness`.

Comparaison pixels : toute sortie raster est décodée vers une représentation
canonique indépendante du format (largeur, hauteur, espace, type d'échantillon
U8/U16/F32) avant comparaison. Sémantique flottante (Q16-HDRI) : NaN égal à NaN
à la même position, Inf égal au même signe, valeurs hors [0,1] comparées sans
clampage lorsque la politique de la suite l'autorise.

Garde-fous obligatoires : hash sha256 de chaque fixture vérifié avant toute
comparaison ; l'ensemble des fichiers produits doit être exactement celui
enregistré (fichier manquant ou supplémentaire = divergence) ; timeout, limite
mémoire et plafonds de taille des sorties appliqués aux deux moteurs ; répertoire
temporaire unique par exécution.

**Seul `pass`** (avec hash vérifié et fixtures couvrant Q8, Q16 et Q16-HDRI pour
chaque variante) **autorise l'état `diff-validé`** dans la matrice de couverture.

### 5.2 Modes d'exécution

- `run --suite <suite> --config <q8|q16|q16-hdri> [--filter]` ;
- `record --suite <suite>` : exécute la référence et fige les sorties ;
- `compare` : compare candidat vs enregistrements ;
- `diff report` : sortie lisible + JSON machine (utilisable en CI) ;
- Pas de réseau requis pour rejouer les suites déjà enregistrées ; le réseau et
  le conteneur ne sont nécessaires que pour `record` ou pour rafraîchir la
  référence.

### 5.3 Divergences

Toute divergence détectée produit une **fixture de régression** committée :

- entrée + opérations + config + sortie de référence + description ;
- statut (`open`, `fixed`, `wontfix-with-rationale` — ce dernier uniquement
  pour les comportements hors périmètre explicitement acceptés par décision
  écrite dans le spec de la phase concernée) ;
- une divergence `fixed` reste dans la suite : une régression ré-active
  l'échec.

### 5.4 Critères de compatibilité

Une fonctionnalité est `diff-validé` lorsque :

- elle existe dans l'inventaire de référence ;
- au moins un cas différentiel couvre chacune de ses variantes documentées
  (options, formats, configs Q8/Q16/Q16-HDRI le cas échéant) ;
- tous les cas passent ;
- les divergences connues sont listées dans la fixture et ont un statut
  explicite.

### 5.5 Critères de performance

Définis en Phase 1, appliqués à partir de la Phase 2 :

- benchmark par opération sur images de taille standard (ex. 1920×1080,
  4000×4000) et par format (decode/encode) ;
- comparaison au temps IM de référence à configuration égale, ratio rapporté ;
- pas de seuil bloquant en Phase 1 ; les rapports sont versionnés et toute
  régression > 10 % entre deux commits est signalée ;
- mémoire résidente pic mesurée ; toute fuite/explosion mémoire est bloquante ;
- les benchmarks tournent dans le même conteneur épinglé (CPU non garanti
  identique : tendances, pas de comparaisons absolues inter-machines).

## 6. Structure du dépôt (validée)

```
magick-rs/
├── Cargo.toml            # workspace
├── crates/
│   ├── magick-core/      # types, couleurs, pipeline, image virtuelle
│   ├── magick-coders/    # décodeurs/encodeurs (PNG, JPEG, …)
│   ├── magick-ops/       # opérations
│   ├── magick-cli/       # binaire `magick`
│   └── magick-abi/       # cdylib MagickCore/MagickWand
├── harness/              # harnais différentiel + corpus
├── inventory/            # inventaire généré (JSON)
├── reference/            # pin, licences et mentions upstream
├── docker/               # images OCI de référence (Q8/Q16/Q16-HDRI)
├── docs/superpowers/specs/
└── README.md, LICENSE-MIT, LICENSE-APACHE, NOTICE
```

- Aucun crate ne dépend d'ImageMagick. `magick-abi` est le seul point d'export
  ABI et n'est pas requis pour construire le reste du workspace.
- Phase 1 livre : `reference/`, `docker/`, `inventory/` (générateur + sortie),
  `harness/` (cœur + corpus synthétique + suites enregistrées), docs. Les crates
  Rust restent vides/stubs jusqu'à la Phase 2.

## 7. Produits livrables de la Phase 1

1. `reference/pin.toml` + `NOTICE` + mentions de licences ;
2. `docker/` : Dockerfile(s) multi-config Q8/Q16/Q16-HDRI (image de base et
   dépendances épinglées par digest/version), publiés sur GHCR et référencés
   uniquement par digest OCI immuable,
   script d'extraction de version/flags/delegates ;
3. générateur d'inventaire + `inventory/*.json` initiaux (CLI, formats,
   symboles, structures, coverage) ;
4. générateur de corpus synthétique déterministe + manifeste ;
5. harnais différentiel (`harness/`) avec `record`, `compare`, `report`,
   suites initiales (PNG/JPEG/GIF de base, `identify`, quelques erreurs) ;
6. suite de fixtures de régression (vides au démarrage, format figé) ;
7. README (indépendance du projet, licence, état, matrices de compatibilité),
   docs de contribution et politique de licence des dépendances ;
8. CI : lint + tests harness (codes de retour attendus vérifiés explicitement),
   job optionnel de comparaison conteneur ;
9. infrastructure de fuzzing (cibles sur les parseurs/décodage du harnais) et de
   benchmarking (criterion) opérationnelle dès la Phase 1.

## 8. Hors périmètre de la Phase 1

- toute implémentation réelle du moteur Rust ;
- tout prototype ABI (Phase 3) ;
- la CLI produit ;
- la distribution.

## 9. Risques et questions ouvertes

- **Disponibilité des images de référence** : construire IM 7 avec delegates
  (ghostscript, lcms, etc.) en conteneur est lourd ; on accepte un ensemble de
  delegates réduit pour les suites initiales, documenté dans le pin, et étendu
  par décision écrite.
- **Stabilité des sorties IM** entre plateformes (libm, freetype, ICU peut
  changer des pixels/texte) : la référence est l'image OCI, pas « IM en
  général » ; les comparaisons hors conteneur sont informatives, pas
  certifiantes.
- **Formats à dépendance externe** (Ghostscript pour PS/PDF, RAW) : delegates
  épinglés, licence et présence dans le conteneur documentées avant toute
  revendication de compatibilité.
- **Taille du corpus** : plafond de taille des fixtures committées (proposition :
  5 Mo par fichier, 50 Mo par suite) ; au-delà, génération à la demande et
  artefacts CI.
