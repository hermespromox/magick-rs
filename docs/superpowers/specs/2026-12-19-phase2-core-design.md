# magick-rs — Phase 2 : socle `magick-core` et tranche verticale PNG/JPEG

**Date :** 2026-12-19
**Statut :** proposition, soumise à revue
**Portée :** Phase 2 du programme de réécriture intégrale d'ImageMagick 7 en Rust :
modèle d'image interne (`magick-core`), codecs PNG/JPEG/PPM, opérations
`-resize`/`-colorspace`/`-depth`/`-strip`/`-quality`, CLI `magick` (alias
`magick-rs`), gate différentiel sur les suites existantes, couverture, licence,
benchmarks et fuzzing.
**Dépôt :** `hermespromox/magick-rs` (public), licence `MIT OR Apache-2.0`,
branche `phase-2` créée depuis `main` (`b7c130d`).
**Référence :** ImageMagick 7.1.2-38, commit
`66f4398441a0cdc08324962a98b0c472f7df0cee`, configurations `q8` / `q16` (défaut) /
`q16-hdri`.
**Documents liés :** spec Phase 1
(`docs/superpowers/specs/2026-12-19-phase1-reference-design.md`), plan Phase 1
(`docs/superpowers/plans/2026-12-19-phase1-reference-harness.md`),
`docs/compatibility-criteria.md`, `docs/license-policy.md`, rapports de recherche
`.superpowers/sdd/2026-12-19-phase2-core/research-{core-model,ecosystem,vertical-slice,harness-integration}.md`.

---

## 1. Contexte et objectif

La Phase 1 a livré le référentiel et le harnais différentiel : pin IM 7.1.2-38
(Q8/Q16/Q16-HDRI en images OCI), inventaire généré (529 entrées de couverture,
toutes `not_implemented`), corpus synthétique déterministe (74 entrées), harnais
`mrs-harness` (`validate` / `record` / `compare` / `report`), **5 suites
enregistrées / 45 cas** :

| Suite | Cas | q8 / q16 / q16-hdri | Cas logiques | `feature` / `variant` |
|---|---|---|---|---|
| `png-basic` | 15 | 5 / 5 / 5 | 5 | `PNG*` / `decode` |
| `jpeg-basic` | 9 | 3 / 3 / 3 | 3 | `JPEG*` / `decode` |
| `gif-basic` | 6 | 2 / 2 / 2 | 2 | `GIF*` / `decode` |
| `identify` | 3 | 1 / 1 / 1 | 1 | `-identify` / `invoke` |
| `errors` | 12 | 4 / 4 / 4 | 4 | aucune (exclu de la couverture) |

Aucun code moteur produit n'existe ; les crates `crates/*` sont des stubs. Rien
n'est déclaré compatible.

**Objectif Phase 2 :** valider l'architecture par une tranche verticale complète
**fichier PNG/JPEG → modèle interne → opération → encodage → comparaison
différentielle**, tout en posant le socle définitif (`magick-core`) qui anticipe
dès sa conception : multicanaux, séquences animées, CMYK, HDRI, profondeurs
1..=16 bits, métadonnées, images plus grandes que la RAM. La tranche n'est pas
un MVP : aucune partie du périmètre final n'est retirée (ruling « pas de
réduction du périmètre final »).

**Gate bloquant Phase 2 (ruling A) :** binaire candidat unique `magick-rs`
(sémantique Q16) comparé en configuration `q16` :

| Suite | Attendu | Exit |
|---|---|---|
| `png-basic` | 5/5 pass, 0 divergence, 0 unsupported, 0 error | 0 |
| `jpeg-basic` | 3/3 pass | 0 |
| `identify` | 1/1 pass | 0 |
| `errors` | 4/4 pass | 0 |

Le gate étendu (vérifié et documenté, **non bloquant initialement**) exécute
`png-basic`, `identify`, `errors` en `q8` et `q16-hdri` ; `jpeg-basic` est
documenté « q16 uniquement » (`jpeg-420-resize64` diverge de ≤1 par échantillon
hors q16).

---

## 2. Décisions actées (rulings A–I)

| # | Décision |
|---|---|
| **A** | **Binaire candidat unique Q16.** `magick-cli` produit deux binaires au comportement identique : `magick` (nom produit) et `magick-rs` (alias pratique ; cible du gate `target/release/magick-rs`). Pas de binaires Q8/Q16-HDRI en Phase 2. Sémantique interne Q16 : stockage des pixels en U16 pour les entrées 8 et 16 bits ; la profondeur source est conservée en métadonnée (`Depth`) pour `identify %z` et le choix de profondeur d'encodage. Gate bloquant : `compare --config q16 --candidate target/release/magick-rs` sur `png-basic` (5/5), `jpeg-basic` (3/3), `identify` (1/1), `errors` (4/4), exit 0. Gate étendu : `png-basic`, `identify`, `errors` aussi sur `q8` et `q16-hdri` ; `jpeg-basic` documenté « q16 uniquement ». |
| **B** | **JPEG décode ET encode via libjpeg-turbo** : crates `turbojpeg = "=1.6.0"` (licence `Unlicense OR MIT`) et `turbojpeg-sys = "=1.2.0"` ; le code C libjpeg-turbo embarqué est sous IJG / Modified BSD-3-Clause / Zlib. Exception autorisée dans `deny.toml`, `docs/license-policy.md` et `NOTICE` (mention IJG + notice libjpeg-turbo). **Version embarquée vérifiée : libjpeg-turbo 3.1.0** (`turbojpeg-sys 1.2.0`, `libjpeg-turbo/CMakeLists.txt`), identique au pin de référence (`docker/ref/sources.lock`). Parité encodeur/décodeur avec la référence exigée. `zune-jpeg`, `zune-image` et `image` **interdits dans les crates produit** (`crates/*`) ; `image` reste un outil du harnais uniquement. |
| **C** | **Messages d'erreur IM verbatim.** Les chaînes `magick: … @ error/<fichier>.c/<Fonction>/<ligne>.` sont des **constantes d'interface observables** reproduites littéralement (table de compatibilité). Aucun code source, header ou binaire ImageMagick n'est copié ni lié ; l'indépendance du projet est préservée. |
| **D** | **Le gate initial porte sur les fixtures existantes.** Les nouveaux cas (`-colorspace`, encodage JPEG, `-depth`, `-strip`, `-quality`) sont dans la portée Phase 2 mais nécessitent un enregistrement réel via Docker/GHCR (package GHCR privé : login requis avec `packages:read`) → tâche séparée **non bloquante**, **jamais de fixtures fabriquées**. Les commandes `record` attendues sont documentées (spec §8.4, plan Tâche 16). |
| **E** | **Couverture : ne pas modifier les règles du harnais.** `-identify` peut être promu `diff-validé` si les 3 configurations (`q8`, `q16`, `q16-hdri`) passent en hash-vérifié ; `PNG*` et `JPEG*` au mieux `partial` (q16 seul, variante `encode` manquante dans les cas enregistrés) ; `GIF*` reste `not_implemented` ; `errors` (sans feature) reste exclu. Toute promotion exige un `--update-coverage` réel sur des rapports sans divergence (et un `coverage-gen apply` combiné pour `diff-validé`, voir §8.3). Si le test Phase 1 `committed_coverage_matches_inventory_and_is_all_not_implemented` échoue après promotion réelle et documentée, il est **adapté explicitement** (jamais contourné). |
| **F** | **Exactitude resize IM = 0 écart exigé** (aucune tolérance). Spike livré (`.superpowers/sdd/2026-12-19-phase2-core/spike-resize.md`) : filtre par défaut **Mitchell (B=C=1/3, support 2)** si `PseudoClass` (palette) ou alpha présent ou agrandissement (`x_factor*y_factor > 1`), sinon **Lanczos `SincFast × SincFast` support 3** ; **les deux fixtures de resize sont Mitchell** (`png-rgba-resize50` : palette+tRNS/alpha ; `jpeg-420-resize64` : agrandissement). Passes séparables **vertical puis horizontal**, sauf `x_factor > 1.15*y_factor` (horizontal d'abord). Fenêtre tronquée `[start,stop) ∩ [0,in_len)` renormalisée par `density` (jamais d'extension clamp), poids et accumulation en `f64` (k croissant, sans FMA/réassociation), `bisect=(o+0.5)/factor+1e-12`, `EPS=1e-12`, `scale_raw=max(1/factor+EPS,1)`. Alpha : canaux couleur `Σ(w·a·v)/Σ(w·a)` avec `a = alpha_u16/65535`, canal alpha = somme pondérée simple séparée. Quantification intermédiaire u16 entre passes via `ClampToQuantum` ; Q16→U8 via `ScaleQuantumToChar(q)=((q+128)-((q+128)>>8))>>8 ≡ floor((q+128)/257)` ; entrée 8 bits `×257`. Prototypes validés à 0 écart : 0/252 (`png-rgba-resize50`) et 0/9408 (`jpeg-420-resize64`, avec décodage libjpeg-turbo 3.1.0). Aucun override de comparaison par cas (ruling G). Détail complet en spec §4.10 et plan Tâche 9. |
| **G** | **Aucun override de comparaison par cas** dans le harnais (`suite.json` inchangé sur ce point). |
| **H** | **`gif-basic` exclu de la tranche** (`GIF*` reste `not_implemented`). `mrs-harness validate --suites suites` continue d'afficher `validated 5 suite(s), 45 case(s)`. |
| **I** | **Périmètre CLI Phase 2 :** `-identify` (sous-commande `identify` + `-format`), `-colorspace`, `-depth`, `-strip`, `-quality`, `-resize`. `magick-coders` n'utilise ni `image` ni le harnais. DAG : `magick-core` ← `magick-coders`, `magick-ops` ; `magick-cli` → les trois ; `magick-abi` reste stub Phase 3. |

**Règles transversales non négociables dès le premier commit Phase 2 :**
limites de décodage (dimensions/allocations) avant toute allocation et aucun
panic sur entrées malformées sont engagés dès la Tâche 1 (garde-fous
d'architecture/dépendances), puis dans chaque décodeur/opération (Tâches 2–12),
avec des tests de régression ciblés (fixtures d'erreur, entrées tronquées) ;
les benches criterion produit complets et le smoke fuzzing sont livrés en
Tâche 15 (modules transversaux, pas différés hors Phase 2). Modèle interne
anticipant multicanaux, séquences, CMYK, HDRI, profondeurs, métadonnées, images
> RAM (cache par lignes/régions + implémentation mémoire en Phase 2 ;
spill/tiled en sous-lot P2 documenté).

---

## 3. Architecture des crates et dépendances

```text
magick-canonical (serde uniquement) ──► harness (magick-harness, inchangé fonctionnellement)
        ▲
        │
magick-core (magick-canonical, thiserror) ──► magick-coders
        │                                  └─► magick-ops
        └──────────────────────────────────► magick-cli (deux bins : magick, magick-rs)
magick-abi : stub cdylib Phase 2 (aucune dépendance nouvelle)
```

| Crate | Rôle | Dépendances Phase 2 |
|---|---|---|
| `magick-canonical` (nouveau) | DTO de comparaison **gelé** : `Raster`, `RasterShape`, `CanonicalColorspace`, `SampleStorage`, constantes `MAX_DECODE_DIMENSION = 16_384`, `MAX_DECODE_ALLOC_BYTES = 256 * 1024 * 1024` | `serde = "=1.0.219"` (derive) |
| `magick-core` | Modèle d'image, canaux, échantillons, conversions, métadonnées, séquences, cache, erreurs, projection canonique | `magick-canonical`, `thiserror = "=2.0.21"` — **aucun** codec, **pas** de `image`, `anyhow`, `serde` direct |
| `magick-coders` | PNG (`png = "=0.18.1"`), JPEG (`turbojpeg = "=1.6.0"`, `turbojpeg-sys = "=1.2.0"`), PPM/PGM (interne) | `magick-core`, `png`, `turbojpeg`, `turbojpeg-sys`, `thiserror` |
| `magick-ops` | `resize`, `colorspace`, `depth`, `strip` | `magick-core`, `thiserror` (resize IM exact implémenté en Rust pur ; `fast_image_resize` non retenu pour la tranche, voir §11) |
| `magick-cli` | Parseur IM ordonné, messages de compatibilité, pipeline, bins `magick` + `magick-rs` | `magick-core`, `magick-coders`, `magick-ops`, `thiserror` (parseur manuel ; clap non requis) |
| `magick-abi` | Stub cdylib | aucune (Phase 3) |
| `harness` (`magick-harness`) | Harnais différentiel | inchange + `magick-canonical` ; `image` passe de `=0.25.6` à `=0.25.10` (aligné sur `png 0.18.1`, supprime les doublons `png`/`zune-*`/`moxcms`, cf. research-ecosystem §4.7 ; les tests harnais doivent passer sans modification fonctionnelle) |

**Interdits (vérifiés par test d'architecture Tâche 1) :**
- `magick-core` ne dépend d'aucun crate produit ni du harnais ; il ne dépend
  jamais de `harness`, `image`, `zune-*`, `turbojpeg`.
- `magick-coders` et `magick-ops` ne dépendent pas l'un de l'autre.
- Aucun crate produit ne dépend de `magick-harness` ni d'ImageMagick.
- `harness` ne dépend d'aucun crate produit (hors DTO `magick-canonical`).
- `image` n'apparaît que dans `harness` (et `fuzz/` si nécessaire au fuzz du
  harnais) ; `zune-jpeg`/`zune-image` n'apparaissent dans aucun crate produit.

**`turbojpeg` :** dépendance de `magick-coders` avec
`default-features = false, features = ["cmake", "require-simd"]` (build C
embarqué statique, libjpeg-turbo 3.1.0 ; `require-simd` fait échouer CMake si
`nasm` manque — pas de repli SIMD silencieux). La CI et les jobs
`fuzz-bench.yml` installent `cmake`, `nasm`, `gcc`, `make`.
`turbojpeg-sys = "=1.2.0"` est déclaré directement dans `magick-coders` pour
forcer la résolution exacte (`turbojpeg 1.6.0` exige `^1.1.1`) ;
`turbojpeg::raw` est réexporté par `turbojpeg`.

---

## 4. Modèle interne `magick-core`

Le modèle interne **n'est pas** `harness::raster::Raster` (DTO de test figé :
calque interleaved + `Vec` + JSON serde). `Raster` est extrait dans
`magick-canonical` (§5) ; `magick-core` a son propre modèle typé, borné, paginé.

### 4.1 Géométrie

```rust
pub struct Geometry { pub width: u32, pub height: u32 }
impl Geometry {
    pub fn new(width: u32, height: u32) -> Result<Self, Error>; // rejette 0
    pub fn pixel_count(self) -> u64;                            // u64::from(w) * u64::from(h)
}

pub struct PixelGeometry { pub width: u32, pub height: u32, pub channels: usize } // défini dans geometry.rs (ré-exporté par cache)

pub struct Region { pub x: u32, pub y: u32, pub width: u32, pub height: u32 }
impl Region { pub fn checked_against(self, geo: PixelGeometry) -> Result<(), Error>; }

pub struct PageGeometry { pub width: u32, pub height: u32, pub x: i32, pub y: i32 }
pub struct Resolution { pub x: f64, pub y: f64, pub units: ResolutionUnits }
pub enum ResolutionUnits { Undefined, PixelsPerInch, PixelsPerCentimeter }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxMode { Fit, Fill, Force } // WxH ; WxH^ ; WxH!

/// Géométrie de -resize : "50%", "64x64", "20x20^", "64x64!", "10x", "x10".
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ResizeGeometry {
    Percent(f64),
    Box { width: Option<u32>, height: Option<u32>, mode: BoxMode },
}
impl core::str::FromStr for ResizeGeometry { type Err = Error; }
impl ResizeGeometry { pub fn target_dimensions(self, width: u32, height: u32) -> Result<(u32, u32), Error>; }
```

Règles de parsing/arrondi exactes (spike `spike-resize.md` §1, `geometry.c` IM 7.1.2-38) :
- `N%` : `largeur' = floor(N * largeur / 100.0 + 0.5)` et idem hauteur
  (demi-supérieur, pas de plafond à 1 dans cette branche ; si le résultat vaut
  0 → `InvalidDimensions`) : 17×13 à 50% → **9×7**.
- `WxH` (Fit, défaut) : `scale = min(W/w, H/h)` ; `WxH^` (Fill) :
  `scale = max(W/w, H/h)` ; `WxH!` (Force) : dimensions forcées telles quelles ;
  `W` seul : `scale = W/w` ; `H` seul (`xH`) : `scale = H/h` ;
  `largeur' = max(floor(scale * w + 0.5), 1)` et idem hauteur. Les formes
  `10x` et `x10` sont acceptées (une seule dimension fournie, l'autre `None`).
- Rejeter `0`, `NaN`/`inf`, chaînes vides, et **les deux dimensions absentes**
  dans une boîte (`"x"`, `"x^"`…). Les flags `>`/`<`/`@aire` et offsets sont
  hors portée Phase 2 (erreur explicite `UnsupportedOperation`).
- Vérifications container 17×13 (spike §1.3, reprises dans les tests Tâche 2/9) :

  | argument | dimensions IM | formule |
  |---|---|---|
  | `50%` | 9×7 | `floor(8.5+0.5)=9`, `floor(6.5+0.5)=7` |
  | `33%` | 6×4 | `floor(5.61+0.5)=6`, `floor(4.29+0.5)=4` |
  | `110%` | 19×14 | `floor(18.7+0.5)=19`, `floor(14.3+0.5)=14` |
  | `64x64` | 64×49 | box-fit |
  | `20x20` | 20×15 | `scale=20/17`, `floor(15.294+0.5)=15` |
  | `20x20^` | 26×20 | `scale=max(20/17,20/13)=20/13`, `floor(26.153+0.5)=26` |
  | `64x64!` | 64×64 | `!` = dimensions forcées |
  | `10x` | 10×8 | `scale=10/17`, `floor(7.647+0.5)=8` |
  | `x10` | 13×10 | `scale=10/13`, `floor(13.076+0.5)=13` |
- `Region::checked_against` calcule `x + width` / `y + height` en `u64` (pas de
  wrap) et exige `<= cols/rows` sinon `Error::RegionOutOfBounds`.
- `PageGeometry` accepte `width/height` plus grands que l'image et des offsets
  `i32` signés (frames GIF/APNG, composites hors cadre).

### 4.2 Échantillons, format, profondeur

Deux notions distinctes :
- **`SampleFormat`** : conteneur physique (`U8`, `U16`, `F32`) — en Phase 2 le
  candidat Q16 utilise `U16` pour toutes les entrées entières 8/16 bits.
- **`Depth`** : bits significatifs de quantification (`1..=16`), métadonnée
  d'encodage et de `identify %z` ; il ne détermine pas la taille du stockage.

```rust
#[non_exhaustive]
pub enum SampleFormat { U8, U16, F32 }
impl SampleFormat {
    pub const fn bits(self) -> u8;   // 8 | 16 | 32
    pub const fn bytes(self) -> usize; // 1 | 2 | 4
    pub const fn is_hdri(self) -> bool; // F32
}

pub struct Depth(u8); // 1..=16
impl Depth {
    pub const BITS_1: Depth; pub const BITS_2: Depth; pub const BITS_4: Depth;
    pub const BITS_8: Depth; pub const BITS_10: Depth; pub const BITS_12: Depth;
    pub const BITS_16: Depth;
    pub fn new(bits: u8) -> Result<Self, Error>; // 1..=16 sinon InvalidDepth
    pub const fn bits(self) -> u8;
    pub fn validate_for(self, format: SampleFormat) -> Result<(), Error>; // depth <= min(format.bits(), 16)
}

pub trait Sample: Copy + Send + Sync + 'static + PartialEq + core::fmt::Debug {
    const FORMAT: SampleFormat;
    fn to_normalized(self) -> f64;                 // u8: v/255 ; u16: v/65535 ; f32: f64::from(v) fidèle
    fn from_normalized_raw(v: f64) -> Self;        // U8/U16: clamp+arrondi ; F32: cast sans clamp (NaN/Inf/−0.0 préservés)
    fn from_normalized_clamped(v: f64) -> Self;    // borne [0,1] pour toutes cibles
}
```

Toutes les mises à l'échelle et tous les arrondis sont centralisés dans
`sample::quantize` (aucun `as u8` dispersé, aucun `f32` intermédiaire pour les
chemins entiers) :

| Opération | Règle |
|---|---|
| source entière `d` bits `v` → normalisé | `x = v / ((1 << d) - 1)` en `f64` |
| normalisé `x` → U8 | `round_half_away(x * 255.0)` clampé `[0,255]` ; NaN → 0 |
| normalisé `x` → U16 | `round_half_away(x * 65535.0)` clampé `[0,65535]` ; NaN → 0 |
| normalisé `x` → F32 | `x as f32` **sans clamp** (conserve hors-[0,1], NaN, ±Inf, `-0.0`) |
| 8 bits → U16 | exact : `u16::from(v) * 257` (= 65535/255) |
| U16 → U8 | `scale_quantum_to_char(q) = ((x) - ((x) >> 8)) >> 8` avec `x = q + 128` (IM `ScaleQuantumToChar`, ≡ `floor((q+128)/257)` ≡ `round_half_away(q*255/65535)` pour tout `q ∈ [0,65535]`, vérifié) |
| `-0.0` F32 | préservé sur les chemins identité (pas de `+ 0.0`) |

Intermédiaires de calcul en `f64`, conversion unique vers `f32`. Les valeurs
F32 ne sont jamais clampées silencieusement : NaN, ±Inf, hors-[0,1] et `-0.0`
sont préservés bit à bit (comparaison `PixelsExact` par `to_bits()` côté
harnais).

### 4.3 Canaux, masques, espace colorimétrique, alpha

```rust
#[non_exhaustive]
pub enum PixelChannel { Red, Green, Blue, Black, Alpha, Index, ReadMask, WriteMask, Meta(u16) }
// Valeurs ABI IM conservées : Red=0, Green=1, Blue=2, Black=3, Alpha=4, Index=5,
// ReadMask=6, WriteMask=7, Meta(i)=8+i.

pub struct PixelTrait(u8); // UNDEFINED=0, COPY=1, UPDATE=2, BLEND=4 ; contains()
pub struct ChannelEntry { pub channel: PixelChannel, pub traits: PixelTrait, pub offset: u8 }
pub struct ChannelMap { entries: Vec<ChannelEntry> }
impl ChannelMap {
    pub fn for_colorspace(cs: Colorspace, alpha: AlphaTrait) -> Result<Self, Error>;
    pub fn entries(&self) -> &[ChannelEntry];
    pub fn len(&self) -> usize;
    pub fn offset(&self, ch: PixelChannel) -> Option<u8>;
    pub fn has_alpha(&self) -> bool;
    pub fn validate(&self, cs: Colorspace, alpha: AlphaTrait, format: SampleFormat, depth: Depth) -> Result<(), Error>;
}

pub struct ChannelMask(u32);
// RED/GRAY=1, GREEN=2, BLUE=4, BLACK=8, ALPHA=16, INDEX=32, READ_MASK=64,
// WRITE_MASK=128, META=256, COMPOSITE_MASK=512, COMPOSITE=31, ALL=134_217_727.

#[non_exhaustive]
pub enum Colorspace { Undefined, SRGB, RGB, Gray, LinearGray, CMYK, /* réservés */ CMY, Lab, XYZ, HSB, YCbCr, Transparent }
impl Colorspace {
    pub const fn color_channels(self) -> u8; // Gray/LinearGray=1, SRGB/RGB=3, CMYK=4, Undefined=0
    pub const fn base_colors(self) -> &'static [PixelChannel];
    pub const fn is_supported_phase2(self) -> bool; // SRGB, RGB, Gray, LinearGray, CMYK
}

/// Parsers de valeurs CLI partagés (définis dans magick-core, pas dans magick-ops/CLI).
pub fn parse_colorspace(name: &str) -> Result<Colorspace, Error>;
// casse ignorée : "gray"/"grey" -> Gray, "lineargray"/"linear-gray" -> LinearGray,
// "srgb" -> SRGB, "rgb" -> RGB, "cmyk" -> CMYK ; autre -> Error::InvalidOptionValue { option: "colorspace", value }
pub fn parse_depth(value: &str) -> Result<Depth, Error>;     // entier 1..=16 ; sinon InvalidOptionValue { option: "depth", .. }
pub fn parse_quality(value: &str) -> Result<u8, Error>;       // entier 1..=100 ; sinon InvalidOptionValue { option: "quality", .. }

#[non_exhaustive]
pub enum AlphaTrait { None, Straight, Premultiplied }
#[non_exhaustive]
pub enum PixelIntensityMethod {
    Undefined, Average, Brightness, Lightness, MS, Rec601Luma, Rec601Luminance,
    Rec709Luma, Rec709Luminance, RMS,
}
```

Invariants : `AlphaTrait::None` ⇔ aucun canal `Alpha` ; `Straight`/`Premultiplied`
⇔ exactement un canal `Alpha`. Convention IM7/PNG : **`0` = transparent,
max = opaque** (ne pas inverser en « opacity » IM6). L'alpha associé
(prémultiplié) est stocké explicitement ; `to_canonical()` désassocie avant
projection.

### 4.4 Accès pixels : valeur normalisée et vues de ligne

```rust
pub struct Pixel {
    pub colorspace: Colorspace, pub alpha_trait: AlphaTrait,
    pub red: f64, pub green: f64, pub blue: f64, pub black: f64,
    pub alpha: f64, pub index: f64,
}
pub struct PixelRef<'a, S: Sample> { /* data + map */ }
pub struct PixelMut<'a, S: Sample> { /* data + map */ }
```

`Image::pixel(x, y) -> Result<Pixel>` et `set_pixel` sont des raccourcis
O(ligne) sur `read_row`/`write_row` ; les chemins critiques (décodeurs,
encodeurs, resize) travaillent par lignes/régions typées (`RowRef`/`RowMut`),
jamais via `Pixel` normalisé ni par slice pleine image.

### 4.5 Cache de pixels, COW, images > RAM

Le trait ne suppose **jamais** une image résidente en RAM :

```rust
pub struct PixelGeometry { pub width: u32, pub height: u32, pub channels: usize }

pub trait PixelCache<S: Sample>: Send + Sync {
    fn geometry(&self) -> PixelGeometry;
    fn read_row(&self, y: u32, out: &mut [S]) -> Result<(), Error>;       // out.len == width*channels
    fn write_row(&mut self, y: u32, row: &[S]) -> Result<(), Error>;
    fn read_region(&self, region: Region, out: &mut [S]) -> Result<(), Error>;
    fn write_region(&mut self, region: Region, src: &[S]) -> Result<(), Error>;
    fn fill(&mut self, sample: S) -> Result<(), Error>;
    fn fork(&self) -> Arc<dyn PixelCache<S>>;                            // copie profonde / snapshot COW borné
    fn try_as_slice(&self) -> Option<&[S]> { None }                      // optimisation seulement
}

pub struct Cache<S: Sample> { backend: Arc<dyn PixelCache<S>> }           // COW explicite par fork()
pub enum Storage { U8(Cache<u8>), U16(Cache<u16>), F32(Cache<f32>) }
pub enum RowRef<'a> { U8(&'a [u8]), U16(&'a [u16]), F32(&'a [f32]) }
pub enum RowMut<'a> { U8(&'a mut [u8]), U16(&'a mut [u16]), F32(&'a mut [f32]) }
```

Implémentations :

| Backend | Statut Phase 2 | Description |
|---|---|---|
| `MemoryCache<S>` | **Livré dans la tranche** | `Vec<S>` interleaved, allocation unique bornée par `Limits`, `try_as_slice() = Some`, `fork` = clone. |
| `TiledCache<S>` + `FileBackend<S>` | **Interfaces gelées dans la tranche, implémentation en sous-lot P2** (après gate) | Tuiles 256×256, LRU, `CachePolicy::Spill { max_memory_bytes, tile }`, fichier temporaire (`tempfile`), `fork` paresseux borné ; option `mmap` (`memmap2`) derrière feature. |

Le `fork` d'un cache paginé ne doit jamais matérialiser toute l'image en RAM
(exigence testée en P2 : budget mémoire constant sur image > RAM).
`try_as_slice` n'est jamais une garantie d'API.

### 4.6 `Image`, `ImageHeader`, métadonnées, `Sequence`, limites

```rust
pub struct ImageHeader {
    // Layout privé (muté via Image pour préserver les invariants) :
    columns: u32, rows: u32, colorspace: Colorspace, alpha_trait: AlphaTrait,
    channel_map: ChannelMap, depth: Depth, class: ImageClass,
    colormap: Vec<Pixel>, // vide si Direct (Pseudo réservé)
    // Champs publics :
    pub page: PageGeometry, pub scene: u32, pub delay: u32, pub duration: u32,
    pub ticks_per_second: Option<i64>, pub iterations: u32, pub start_loop: Option<i64>,
    pub dispose: DisposeOp, pub orientation: Orientation, pub compression: Compression,
    pub quality: u8, pub resolution: Resolution, pub gamma: Option<f64>,
    pub background: Pixel, pub border: Pixel, pub matte: Pixel, pub transparent: Pixel,
    pub rendering_intent: RenderingIntent, pub intensity: PixelIntensityMethod,
    pub filename: Option<String>, pub magick: Option<String>, pub metadata: Metadata,
}
pub struct Image { header: ImageHeader, pixels: Storage }
```

API clé :

```rust
impl Image {
    pub fn new(geometry: Geometry, colorspace: Colorspace, alpha_trait: AlphaTrait,
               format: SampleFormat, depth: Depth, limits: &Limits) -> Result<Self, Error>;
    pub fn from_storage(header: ImageHeader, pixels: Storage, limits: &Limits) -> Result<Self, Error>;
    pub fn geometry(&self) -> Geometry;
    pub fn columns(&self) -> u32; pub fn rows(&self) -> u32;
    pub fn colorspace(&self) -> Colorspace; pub fn alpha_trait(&self) -> AlphaTrait;
    pub fn class(&self) -> ImageClass; pub fn format(&self) -> SampleFormat;
    pub fn depth(&self) -> Depth; pub fn channel_map(&self) -> &ChannelMap;
    pub fn channel_mask(&self) -> ChannelMask; pub fn channels(&self) -> usize;
    pub fn header(&self) -> &ImageHeader;
    pub fn header_mut(&mut self) -> &mut ImageHeader; // champs publics seulement
    pub fn metadata(&self) -> &Metadata; pub fn metadata_mut(&mut self) -> &mut Metadata;
    pub fn pixels(&self) -> &Storage; pub fn pixels_mut(&mut self) -> &mut Storage;
    pub fn set_depth(&mut self, depth: Depth) -> Result<(), Error>;
    pub fn transform_colorspace(&mut self, target: Colorspace) -> Result<(), Error>;
    pub fn set_alpha_trait(&mut self, trait_: AlphaTrait) -> Result<(), Error>;
    pub fn alpha_associate(&mut self) -> Result<(), Error>;
    pub fn alpha_disassociate(&mut self) -> Result<(), Error>;
    pub fn pixel(&self, x: u32, y: u32) -> Result<Pixel, Error>;
    pub fn set_pixel(&mut self, x: u32, y: u32, pixel: &Pixel) -> Result<(), Error>;
    pub fn read_row(&self, y: u32, out: &mut RowMut<'_>) -> Result<(), Error>;
    pub fn write_row(&mut self, y: u32, row: RowRef<'_>) -> Result<(), Error>;
    pub fn validate(&self) -> Result<(), Error>;
    pub fn to_canonical(&self) -> Result<magick_canonical::Raster, Error>;
    pub fn to_canonical_with(&self, opts: &CanonicalOptions) -> Result<magick_canonical::Raster, Error>;
    pub fn from_canonical(r: &magick_canonical::Raster, format: SampleFormat, depth: Depth) -> Result<Image, Error>;
}
impl Clone for Image { /* header.clone() + Storage::fork COW */ }
```

Séquences : `Sequence(Vec<Image>)` (pas de liste chaînée ; l'ABI Phase 3
reconstruira `previous/next`). `delay`, `duration`, `ticks_per_second`,
`iterations`, `page`, `dispose`, `scene` vivent **par frame** (fidèle à
`_Image`). Helpers `delay_millis`, `set_delay_millis`, `set_loop` (applique à
toutes les frames) ; `from_frames` refuse une séquence vide ; opération CLI
appliquée à toutes les frames.

Métadonnées :

```rust
pub struct ProfileName(String); // ASCII minuscule non vide : "icc", "exif", "xmp", "iptc", "8bim"
pub struct Profile { pub name: ProfileName, pub data: std::sync::Arc<[u8]> }
#[derive(Default)]
pub struct Metadata {
    profiles: BTreeMap<ProfileName, Profile>,   // profils bruts, octet pour octet
    properties: BTreeMap<String, String>,       // comment, label, caption, date:create, ...
    artifacts: BTreeMap<String, String>,        // transitoires (png:compression-level, delegate:*)
}
impl Metadata {
    pub fn profile(&self, name: &str) -> Option<&Profile>;
    pub fn set_profile(&mut self, name: &str, data: impl Into<Arc<[u8]>>) -> Result<(), Error>;
    pub fn remove_profile(&mut self, name: &str) -> Option<Profile>;
    pub fn profiles(&self) -> impl Iterator<Item = &Profile>;
    pub fn property(&self, key: &str) -> Option<&str>;
    pub fn set_property(&mut self, key: &str, value: impl Into<String>);
    pub fn comment(&self) -> Option<&str>;
    pub fn set_comment(&mut self, text: impl Into<String>);
    pub fn artifact(&self, key: &str) -> Option<&str>;
    pub fn set_artifact(&mut self, key: &str, value: impl Into<String>);
    pub fn strip(&mut self);                     // -strip : vide profils + propriétés
    pub fn without_artifacts(&self) -> Metadata; // sérialisation/encodage
}
```

- **Modèle complet dès le socle** (profils/propriétés/artefacts + en-tête
  résolution/orientation/commentaire), **préservation** des profils bruts.
- L'extraction structurée EXIF (`exif:*`) et la **validation différentielle
  métadonnées** ne sont pas dans la tranche : le harnais Phase 1 renvoie
  `Unsupported` pour `ComparisonMode::Metadata`. P0 = modèle + préservation +
  tests unitaires ; extraction brute des chunks PNG/JPEG par les codecs et
  round-trip = sous-lot P2.

Limites et politique de cache (séparées des `Limits` du harnais) :

```rust
pub struct Limits {
    pub max_width: u32,             // défaut 16_384 (= MAX_DECODE_DIMENSION)
    pub max_height: u32,            // défaut 16_384
    pub max_pixels: Option<u64>,    // None par défaut
    pub max_memory_bytes: u64,      // défaut 256 MiB (= MAX_DECODE_ALLOC_BYTES)
    pub max_disk_bytes: Option<u64>,// budget spill (P2)
    pub temporary_path: Option<PathBuf>, // défaut MAGICK_TEMPORARY_PATH / TMPDIR
}
pub enum CachePolicy {
    Memory,                                      // défaut tranche ; erreur si > budget
    Spill { max_memory_bytes: u64, tile: u32 },  // P2
    MemoryMapped { tile: u32 },                  // P2 optionnel (feature "mmap")
}
```

`harness::case::Limits` (timeout 30 s, VmHWM 2 GiB, 64 MiB/flux, 256 MiB/total)
reste au niveau harnais ; `magick_core::Limits` est la limite structurelle des
décodeurs/modèle (anti-bombe). Ne pas les fusionner.

### 4.7 Invariants et validation

`Image::validate()` (appelé par `from_storage`, à la sortie de chaque décodeur
et avant chaque encodeur) :

| # | Invariant | Erreur |
|---|---|---|
| I1 | `columns >= 1`, `rows >= 1` | `InvalidDimensions` |
| I2 | `columns <= max_width`, `rows <= max_height` | `DimensionLimitExceeded` |
| I3 | `columns*rows*channels*bytes` en `checked_mul` (u64), sans overflow ; ≤ budget si `CachePolicy::Memory` | `AllocationLimitExceeded` |
| I4 | `ChannelMap` : offsets = permutation de `0..channels`, canaux uniques, au moins un canal couleur, `len == geometry.channels` | `InvalidChannelMap` |
| I5 | Canaux de base conformes à `Colorspace::color_channels()` (Gray: 1 slot Red ; SRGB/RGB: R,G,B ; CMYK: R,G,B,Black) | `InvalidChannelMap` |
| I6 | `AlphaTrait::None` ⇔ pas de canal Alpha ; `Straight`/`Premultiplied` ⇔ exactement un Alpha | `AlphaChannelPresent` / `AlphaChannelMissing` |
| I7 | `depth.bits() <= min(format.bits(), 16)` | `DepthExceedsFormat` |
| I8 | `Pseudo` ⇔ canal Index + colormap non vide ; `Direct` ⇔ colormap vide, pas d'Index (P2 : toujours Direct) | `InvalidChannelMap` |
| I9 | `Storage::format() == header.format` et `Storage::geometry() == PixelGeometry{columns,rows,channels}` | `SampleFormatMismatch` / `ChannelLayoutMismatch` |
| I10 | Toute ligne a exactement `width*channels` échantillons ; toute région vérifie `Region::checked_against` | `RegionOutOfBounds` |
| I11 | F32 : la validation ne modifie aucun échantillon (NaN/Inf/hors-[0,1]/−0.0 préservés) | — |
| I12 | Profils : nom ASCII minuscule non vide ; `Profile.name == clé` | `InvalidProfileName` |
| I13 | `Sequence` non vide à la construction ; chaque frame valide | `SequenceEmpty` / `Validation` |

Points d'application : constructeurs publics ; décodeurs (après parsing
d'en-tête **avant** allocation, puis avant retour) ; `set_depth`,
`transform_colorspace`, `set_alpha_trait` ; avant `to_canonical` et avant
encodage. Aucune revalidation complète à chaque écriture de ligne (dimensions
fixes → contrôle de longueur uniquement).

### 4.8 Erreurs

Un enum unique `magick_core::Error` (`Display` + `std::error::Error`), pas
d'`anyhow` dans l'API publique :

```rust
#[non_exhaustive]
pub enum Error {
    InvalidDimensions { width: u32, height: u32 },
    DimensionLimitExceeded { width: u32, height: u32, max_width: u32, max_height: u32 },
    AllocationLimitExceeded { required_bytes: u64, limit_bytes: u64 },
    InvalidDepth { bits: u8 },
    DepthExceedsFormat { depth: u8, format: SampleFormat },
    InvalidChannelMap { reason: String },
    ChannelLayoutMismatch { expected: usize, actual: usize },
    UnsupportedColorspace(Colorspace),
    ColorspaceConversion { from: Colorspace, to: Colorspace, reason: &'static str },
    RegionOutOfBounds { region: Region, geometry: PixelGeometry },
    SampleFormatMismatch { expected: SampleFormat, actual: SampleFormat },
    AlphaChannelMissing,
    AlphaChannelPresent,
    AlphaNotRepresentable,
    InvalidProfileName(String),
    ImageTooLargeForCanonical { required: u64 },
    CacheIo { path: Option<PathBuf>, source: std::io::Error },
    SequenceEmpty,
    EmptyImage,
    Validation { field: &'static str, reason: String },
    InvalidOptionValue { option: &'static str, value: String },
    UnsupportedLayout,
    UnsupportedOperation(&'static str),
}
pub type Result<T> = std::result::Result<T, Error>;
```

`magick-coders`/`magick-ops` enveloppent (`CoderError`, `Error::Core(#[from])`) ;
la CLI mappe vers les chaînes IM verbatim et l'exit code 1 (§7).

### 4.9 Conversions de couleurs et alpha

Espace pivot : sRGB/RGB normalisé `0..=1`, **aucune gestion de profils ICC** en
Phase 2 (profils = données opaques préservées ; point d'extension
`trait ColorTransform` dans `convert.rs`).

- `gray_to_rgb(g) = [g, g, g]`.
- `rgb_to_gray(r,g,b, method: PixelIntensityMethod) -> f64` : centralisé ;
  `PixelIntensityMethod::Undefined` (défaut IM) à confirmer par un cas
  enregistré (Tâche 16) — ne pas graver de coefficients non vérifiés comme
  « compatibles » ; les méthodes explicites (Rec601Luma, Rec709Luma, Average,
  Lightness, MS, RMS, Brightness, Rec601/709Luminance) sont implémentées et
  testées unitairement.
- `cmyk_to_rgb(c,m,y,k) = [(1-c)(1-k), (1-m)(1-k), (1-y)(1-k)]` ;
  `rgb_to_cmyk` : `k = 1 - max(r,g,b)` ; si `k == 1` → `c = m = y = 0` sinon
  `(1-x-k)/(1-k)`. Conversion **sans ICC**, non garantie IM ; le harnais Phase 1
  convertit les PAM/TIFF/JPEG CMYK en RGB au décodage. La tranche PNG/JPEG
  n'émet pas de CMYK en sortie ; le modèle et `transform_colorspace` supportent
  CMYK nativement.
- `alpha_associate` : `c *= a` ; `alpha_disassociate` : `c /= a` si `a > 0`
  sinon `0`. En F32, pas de clamp ; en U8/U16 arrondi centralisé via
  `from_normalized_clamped`. `a == 0` → couleur 0. `set_alpha_trait` ajoute un
  canal alpha opaque (`1.0`) ; le retrait rend les couleurs opaques.
- En F32, une conversion linéaire de NaN/Inf reste NaN/Inf (pas de clamp ni de
  normalisation sur chemins identité).

### 4.10 `-resize` IM exact (faits du spike `spike-resize.md`)

Le filtre par défaut de `-resize` **n'est pas toujours Lanczos**
(`resize.c:4034-4044` IM 7.1.2-38) :
- filtre explicite si fourni (hors Phase 2) ; `Point` si dimensions inchangées ;
- **Mitchell** (`CubicBC`, `B = C = 1/3`, support 2, blur 1) si l'image est
  `PseudoClass` (PNG palette), **ou** a un canal alpha, **ou** est agrandie
  (`x_factor * y_factor > 1.0`) ;
- sinon **Lanczos** (`SincFast × SincFast`, support 3) : `weight(x) =
  SincFast(|x|/3) * SincFast(|x|)`.
- Les deux fixtures de resize sont **Mitchell** : `png-rgba-resize50@q16`
  (entrée palette+tRNS/alpha) et `jpeg-420-resize64@q16` (agrandissement
  64/17). Un `-resize 50%` sur PNG RGB `DirectClass` ou JPEG RGB est Lanczos
  (contrôle spike 0/189).
- `SincFast` branche Q16 (`MAGICKCORE_QUANTUM_DEPTH <= 16`) : polynôme en `xx =
  x²` pour `x <= 4.0` avec les 10 coefficients du prototype spike
  (`C[0..10]` exacts, voir plan Tâche 9) multiplié par
  `(xx-1)(xx-4)(xx-9)(xx-16)`, sinon `sin(πx)/(πx)`.
- Coefficients Mitchell : `B=C=1/3`, `twoB=2B` ;
  `c0=1-B/3=8/9`, `c1=-3+twoB+C=-2`, `c2=2-1.5B-C=7/6`, `c3=(4/3)B+4C=16/9`,
  `c4=-8C-twoB=-10/3`, `c5=B+5C=2`, `c6=(-1/6)B-C=-7/18` ;
  `CubicBC(x) = c0 + x(x(c1 + x c2))` si `x<1`, `c3 + x(c4 + x(c5 + x c6))`
  si `1<=x<2`, `0` si `x>=2`.

**Algorithme (Q16, u16 entrelacé)** — constantes et ordre exacts :
- `EPS = 1e-12`, `QR = 65535.0`, `QSCALE = 1/65535.0` ;
  `safe_reciprocal(x) = sign / EPS` si `sign*x < EPS` (≈ ±1e12), sinon `1/x` ;
  `ClampToQuantum(q)` : NaN ou `q<=0` → 0, `q>=65535` → 65535, sinon
  `(u16)(q+0.5)` (troncature) ;
  `ScaleQuantumToChar(q) = ((q+128) - ((q+128)>>8)) >> 8`, identique à
  `floor((q+128)/257)` pour tout `q ∈ [0,65535]` (vérifié exhaustivement).
- Entrée 8 bits → Q16 : `v * 257`. Passe intermédiaire stockée en `u16` via
  `ClampToQuantum` (une quantification par passe).
- Pour une passe de dimension (`out_len`, `in_len`, `factor`) :
  `scale_raw = max(1/factor + EPS, 1)` ; `support = scale_raw * filter.support`
  (2.0 Mitchell, 3.0 Lanczos) ; `scale = safe_reciprocal(scale_raw)`.
  Pour chaque sortie `o` : `bisect = (o+0.5)/factor + EPS` ;
  `start = (usize)max(bisect - support + 0.5, 0.0)` (troncature),
  `stop = (usize)min(bisect + support + 0.5, in_len)`, `n = stop-start` ;
  poids `w[k] = weight(scale * (p - bisect + 0.5))` pour `p = start+k`,
  `density = Σ w[k]` ; si `density != 0 && density != 1`,
  `d = safe_reciprocal(density)` et `w[k] *= d`. **Aucune extension clamp des
  bords** : la fenêtre est simplement intersectée avec `[0, in_len)` puis
  renormalisée.
- Accumulation en `f64`, ordre `k` croissant, canal par canal, **sans FMA**
  (`mul_add`) ni réassociation SIMD/parallèle sur les sommes (parallélisme
  autorisé uniquement par lignes/colonnes de sortie indépendantes).
- **Alpha** : canaux couleur `Σ(w·a·v)/Σ(w·a)` avec
  `a = w * QSCALE * alpha_u16`, puis `ClampToQuantum(safe_reciprocal(gamma) * num[c])` ;
  canal alpha séparément en somme pondérée simple `Σ(w·alpha)` puis
  `ClampToQuantum`. Ne pas prémultiplier/déprémultiplier avec arrondis
  intermédiaires. Un resize canal-par-canal naïf diverge de 182/252 sur la
  fixture PNG.
- Ordre des passes : `x_factor = cols * safe_reciprocal(w_in)`,
  `y_factor = rows * safe_reciprocal(h_in)` ; **vertical puis horizontal**
  (`filter_pass` vertical puis horizontal), **sauf**
  `x_factor > 1.15 * y_factor` (`CachePenaltyFactor`) où horizontal puis
  vertical. Pour les deux fixtures : vertical puis horizontal.
- Dimensions : §4.1 (spike §1.3, 9 formules).
- Validation spike : 0/252 (`png-rgba-resize50@q16`, Mitchell+alpha) et
  0/9408 (`jpeg-420-resize64@q16`, Mitchell RGB avec entrée libjpeg-turbo
  3.1.0) ; contrôle Lanczos RGB 0/189.
- **Limite connue `PseudoClass`** : notre décodeur PNG étend les palettes en
  `DirectClass` `RGB(A)` ; une palette **sans alpha** en réduction IM serait
  Mitchell (car `PseudoClass`) alors que le candidat la traiterait Lanczos.
  Aucune fixture du gate n'est dans ce cas (palette+tRNS ⇒ alpha ⇒ Mitchell
  dans les deux cas ; palette sans tRNS n'est pas réduite dans les fixtures).
  Ce cas est traité en sous-lot P2 (`ImageClass::Pseudo` + colormap) et
  documenté comme divergence connue hors gate.
- `q8`/`q16-hdri` : formules IM différentes (`Quantum` u8/f32, clamp HDRI) —
  hors sémantique Q16 du candidat unique (ruling A).

---

## 5. `magick-canonical` et projection canonique

### 5.1 Extraction du DTO de comparaison

`magick-canonical` est un crate minuscule et **gelé**, dépendant uniquement de
`serde` (derive), contenant :

```rust
#[serde(rename_all = "snake_case")]
pub enum CanonicalColorspace { Gray, GrayAlpha, RGB, RGBA, CMYK, CMYKA, Unknown }

#[serde(tag = "type", content = "samples", rename_all = "snake_case")]
pub enum SampleStorage { U8(Vec<u8>), U16(Vec<u16>), F32(Vec<f32>) }

pub struct Raster { pub width: u32, pub height: u32,
                    pub colorspace: CanonicalColorspace, pub storage: SampleStorage }
pub struct RasterShape { pub width: u32, pub height: u32, pub colorspace: CanonicalColorspace }
pub const MAX_DECODE_DIMENSION: u32 = 16_384;
pub const MAX_DECODE_ALLOC_BYTES: u64 = 256 * 1024 * 1024;
```

`Raster` garde ses méthodes (`channels`, `shape`, `from_fuzz_bytes`) et son JSON
exact : variantes `"gray"`, `"rgb"`, … et `{"type":"u8","samples":[...]}`.

`harness/src/raster.rs` conserve **exactement son API publique** via ré-export :

```rust
pub use magick_canonical::{
    CanonicalColorspace as Colorspace, Raster, RasterShape, SampleStorage,
    MAX_DECODE_ALLOC_BYTES, MAX_DECODE_DIMENSION,
};
// decode_to_raster, parse_pam, validate_pnm_header restent dans harness/src/raster.rs
```

Les tests Phase 1 (`harness/tests/compare.rs`, `bench_smoke.rs`, cible de fuzz
`compare_rasters`, JSON golden) doivent continuer de compiler et passer **sans
modification fonctionnelle**. `harness/Cargo.toml` ajoute la dépendance chemin
`magick-canonical`.

### 5.2 Projection `magick-core -> Raster`

Le chemin de comparaison Phase 2 reste **fichier → `harness::raster::decode_to_raster`**
des deux côtés (le décodeur `image` du harnais est un canonicaliseur de test,
jamais un oracle de pixels du produit ; `magick-core` n'entre pas dans ce
chemin). `Image::to_canonical()` sert aux tests bibliothèque et à un futur mode
natif.

| `Colorspace` | `AlphaTrait` | `CanonicalColorspace` | `SampleStorage` |
|---|---|---|---|
| `Gray` / `LinearGray` | `None` | `Gray` | selon `SampleFormat` (U8→U8, U16→U16, F32→F32) |
| `Gray` / `LinearGray` | `Straight`/`Premultiplied` | `GrayAlpha` | idem |
| `SRGB` / `RGB` | `None` | `RGB` | idem |
| `SRGB` / `RGB` | `Straight`/`Premultiplied` | `RGBA` | idem |
| `CMYK` | `None` | `CMYK` | idem |
| `CMYK` | `Straight`/`Premultiplied` | `CMYKA` | idem |
| autre (`Lab`, …) | — | `UnsupportedLayout` | — |
| `Pseudo` | — | expansion palette → `RGB(A)` | — |

```rust
pub struct CanonicalOptions {
    pub format: Option<SampleFormat>,       // None = format natif ; Some = conversion explicite
    pub alpha: Option<AlphaTrait>,          // None = Straight (désassocie) ; Some(Premultiplied) = tel quel
    pub fail_on_non_layout_channels: bool,  // défaut true : erreur si masks/meta/index présents
}
impl Image {
    pub fn to_canonical(&self) -> Result<magick_canonical::Raster, Error>;
    pub fn to_canonical_with(&self, opts: &CanonicalOptions) -> Result<magick_canonical::Raster, Error>;
    pub fn from_canonical(r: &magick_canonical::Raster, format: SampleFormat, depth: Depth) -> Result<Image, Error>;
}
impl Sequence { pub fn to_canonical(&self) -> Result<Vec<magick_canonical::Raster>, Error>; }
```

Règles :
- **aucune conversion U8↔U16↔F32 cachée** : la variante `SampleStorage` est celle
  du `SampleFormat` natif ; un consommateur qui veut un autre type le demande
  explicitement via `CanonicalOptions`.
- `Premultiplied` est désassocié avant projection (sauf
  `alpha: Some(Premultiplied)`).
- `ReadMask`/`WriteMask`/`Meta`/`Index` ne sont pas projetés
  (`fail_on_non_layout_channels` contrôle l'erreur stricte).
- La projection matérialise l'image en `Vec` ; sur cache > RAM, l'appelant
  fournit une limite et obtient `ImageTooLargeForCanonical`. Les encodeurs
  utilisent `for_each_row`/`read_row`, jamais `to_canonical`.

### 5.3 Invariants HDRI / exactitude

- `SampleStorage::F32` du harnais et `Storage::F32` du core partagent la
  convention `0..1` nominal **sans clamp** pour les valeurs produites par le
  core ; NaN/±Inf/hors-[0,1]/−0.0 préservés bit à bit.
- `PixelsExact` compare F32 par `to_bits()` : le core ne doit jamais normaliser
  un flottant sur un chemin identité.
- Pour Q16/Q8 entiers, éviter tout intermédiaire `f32` ; le stockage typé
  `Cache<u16>` permet le calcul en `f64`/entier avec arrondi centralisé.

---

## 6. Frontière codecs (`magick-coders`)

Le codec est une frontière pure : `Image` est la représentation décodée ; le
modèle ne contient pas de « blob ». Pour images > RAM, l'interface streaming
(`BlobSource`/`Read`+`Write`, lignes) est anticipée mais la Phase 2 lit/écrit
les octets en mémoire (plafonnés).

```rust
pub struct DecodeOptions {
    pub limits: Limits,
    pub cache: CachePolicy,
    pub first_frame_only: bool,
}
pub struct EncodeOptions {
    pub quality: Option<u8>,   // JPEG : défaut IM 92 ; sans effet PNG/PPM
    pub strip: bool,           // déjà appliqué par magick-ops le cas échéant
    pub progressive: bool,     // JPEG : false en Phase 2 (-interlace JPEG hors scope CLI)
}
pub enum CoderError {
    UnknownFormat { hint: Option<String> },
    UnsupportedFormat { format: String },
    Truncated { format: &'static str },
    InvalidData { format: &'static str, detail: String },
    UnsupportedColorspace(Colorspace),
    Limit(magick_core::Error),
    Core(magick_core::Error),
}
pub fn decode(bytes: &[u8], hint: Option<&str>, opts: &DecodeOptions) -> Result<Sequence, CoderError>;
pub fn encode(image: &Image, format: &str, opts: &EncodeOptions) -> Result<Vec<u8>, CoderError>;
pub fn encode_sequence(seq: &Sequence, format: &str, opts: &EncodeOptions) -> Result<Vec<u8>, CoderError>;
```

### 6.1 Détection d'entrée

Détection par **signature (magic)** d'abord, extension en repli :
- PNG : `89 50 4E 47 0D 0A 1A 0A` ; signature reconnue mais données insuffisantes
  → `CoderError::Truncated { format: "PNG" }` (message `insufficient image data
  in file ...`).
- JPEG : `FF D8 FF` ; PNM : `P5`/`P6` (lu par le codec PPM interne).
- Magic inconnu et hint inconnu (ex. `image.bin`) → `UnknownFormat` (message
  `no decode delegate for this image format ...`).

### 6.2 PNG — `png = "=0.18.1"`

**Décodage** : `Decoder::new` / `new_with_limits` avec `png::Limits { bytes }`
relevé au budget `Limits` (jamais la valeur par défaut 64 MiB sans contrôle),
`Transformations::IDENTITY` (ne pas laisser `png` tronquer 16→8 ni gérer la
palette à notre place), lecture des en-têtes puis validation **avant**
allocation, remplissage ligne par ligne dans `Image` (`for_each_row` à
l'encodage ; `write_row` au décodage).
- Types couleur : Gray, RGB, Palette, GrayAlpha, RGBA ; profondeurs 1/2/4/8/16 ;
  `tRNS` ; entrelacement (géré par `png`).
- Palette (+ tRNS) → expansion **Direct** `RGB` (sans tRNS) ou `RGBA` (avec
  tRNS). `ImageClass::Pseudo` n'est pas requis pour la tranche ; conséquence
  connue : une palette sans alpha réduite utiliserait Lanczos au lieu du
  Mitchell IM (`PseudoClass`), voir §4.10 et §11 (hors fixtures du gate).
- Stockage Q16 : 8 bits → U16 (`v * 257`) ; 16 bits → U16 direct. `Depth` =
  profondeur source (8 ou 16 pour les fixtures ; 1/2/4 conservés en métadonnée).
- Les profils/chunks bruts (iCCP, eXIf, iTXt XMP, tEXt/COM) → `Metadata`
  (extraction brute, sous-lot P2, sans impact pixels).

**Encodage PNG** : type couleur dérivé de l'espace/alpha du modèle :
`Gray` → Grayscale (color type 0), `SRGB/RGB` → RGB (2), `SRGB/RGB + alpha` →
RGBA (6) ; `CMYK` → `UnsupportedColorspace` (pas de sortie CMYK Phase 2).
Profondeur d'écriture : **8 bits si `image.depth() <= 8`**, sinon 16 bits
(conversion U16→U8 via `sample::quantize`, arrondi demi-supérieur). Compression
déterministe (`Compression::Fast`/`Balanced`), le harnais compare les rasters
décodés, pas les octets PNG. Écriture via `for_each_row`, sans `to_canonical`.
Les sorties attendues par les fixtures sont toutes 8 bits : `RGBA` pour
`png-rgba-to-png`/`png-rgba-resize50`, `Gray` pour `png-gray-to-png`, `RGB`
pour `png-palette-to-png` et les sorties dérivées de JPEG.

### 6.3 JPEG — `turbojpeg = "=1.6.0"` / libjpeg-turbo 3.1.0 (spike `spike-jpeg-turbojpeg.md`)

Le spike a établi expérimentalement : décodage **bit-exact 0/663** sur les 3
fixtures, encodage **byte-identical** avec IM aux réglages ci-dessous, build
vendor statique (`libturbojpeg.a`, pas de dépendance runtime C), API TurboJPEG 3
(`tj3*`).

**Décodage** :
- `Decompressor::new()`, `read_header(bytes)` pour obtenir dimensions/sous-
  échantillonnage **avant** allocation ; vérifier `Limits` (dimensions,
  `width*height*canaux*bytes`, budget) avec `checked_mul` ;
  `set_max_memory(Option<usize>) -> Result<()>`.
- **Défauts crate = défauts IM** : `fastDCT = false` (`JDCT_ISLOW`),
  `fastUpsample = false` (`do_fancy_upsampling = TRUE`). **Ne jamais appeler
  `set_fast_upsample(true)` ni activer FASTDCT en décodage** (contre-épreuves :
  FASTDCT = 549/479/490 diffs ; FASTUPSAMPLE = 629 diffs max 78 sur 4:2:0).
- `read_header()` peut réussir sur un fichier tronqué ; il n'est **pas** une
  validation complète : exiger `decompress()` `Ok` avant toute sortie.
- **`accept_warnings = false` (défaut, strict) en produit ; ne pas appeler
  `set_accept_warnings(true)`.** Tout warning TurboJPEG devient une erreur
  codec (exit 1, aucun fichier partiel).
- Sortie décodée en `u8` entrelacé : `turbojpeg::Image { pixels, width, pitch,
  height, format }` (pas de `Image::new` ; `pitch >= width * format.size()`,
  `pixels.len() >= pitch * height`). `PixelFormat::RGB` pour 3 composantes
  (`YCbCr`, 4:4:4/4:2:0, progressif), `PixelFormat::Gray` pour 1 composante.
- **CMYK/YCCK** : TurboJPEG ne convertit pas CMYK→RGB
  (`Unsupported color conversion request`). Décoder en `PixelFormat::CMYK`,
  puis inverser pour la convention interne IM : `C_im = 255 - C_tj` (idem
  M/Y/K). Conversion sRGB d'IM reproduite exactement depuis les octets TJ :
  `rgb[c] = round(C_tj * K_tj / 255)` par composante (R←C, G←M, B←Y ; vérifié
  0/663), équivalent `(255 - C_im) * (255 - K_im) / 255` arrondi.
- Sortie Q16 : `u8` → `u16` (`v * 257`), `Depth::BITS_8`. Les fixtures
  `jpeg-q95`, `jpeg-420`, `jpeg-progressive` : **0 écart** exigé (les
  divergences `image`/`zune-jpeg` étaient 18–28 échantillons ≤2).
- Erreurs IM vs produit (divergence connue documentée) : IM accepte un JPEG
  baseline tronqué avec `exit 0` + warnings, et renvoie `exit 1` sur un
  progressif tronqué. **Le produit est strict** : tout JPEG tronqué (baseline
  ou progressif) → erreur, exit 1, aucune sortie ; ne jamais ajouter de fixture
  baseline tronquée `expected_exit: 0` au harnais (un cas tronqué progressif
  `expected_exit: 1` est compatible).
- Mapping erreurs : `turbojpeg::Error::TurboJpegError(msg)` →
  `CoderError::Truncated { format: "JPEG" }` si message de fin prématurée/données
  incomplètes, sinon `CoderError::InvalidData { format: "JPEG", detail }`.

**Encodage** — reproduire exactement `coders/jpeg.c` d'IM 7.1.2-38 :
- `optimize_coding = TRUE` (`optimize = 1`) ;
- sampling : `4:4:4` (`TJSAMP_444` / `Subsamp::None`) si `quality >= 90`,
  sinon `4:2:0` (`TJSAMP_420` / `Sub2x2`) ;
- DCT : `FASTDCT = 1` (`JDCT_IFAST`) si `quality <= 90`, sinon `0` (`JDCT_ISLOW`) ;
- progressif : `progressive = true` seulement si `-interlace JPEG` (hors scope
  CLI Phase 2 ; paramètre `progressive: false` par défaut) ;
- qualité par défaut IM : **92**. `quality` est dans `1..=100`.
- **API** : la façade sûre `Compressor` n'expose pas `FASTDCT` (elle va jusqu'à
  `quality = 95`, défaut 95, `optimize = false`, `subsamp = None` mais pas le
  DCT). Pour être byte-identical à IM, **tout l'encodage passe par
  `turbojpeg::raw`** (`tj3Init(TJINIT_COMPRESS)`, `tj3Set` des params
  `QUALITY`, `SUBSAMP`, `OPTIMIZE`, `FASTDCT`, `PROGRESSIVE`,
  `tj3Compress8(..., TJPF_RGB, ...)`, copie du buffer, `tj3Free`,
  `tj3Destroy`). Pièges de types : `TJPARAM_*` en `i32` pour `tj3Set`,
  longueur `u64` pour `tj3Compress8`, `tj3Free(*mut c_void)`.
  Vérifié byte-identical : q92/q95/q91/q96/q98, q90/q50/q60/q75/q85/q89,
  q92 + `-sampling-factor 4:2:2/4:2:0`, q92 progressif (tailles et octets
  identiques ; sans `optimize=true` ou sans `fastDCT=1` à q≤90, divergence).
- Entrée RGB/Gray 8 bits : Q16/U16 quantifié en U8 via `sample::quantize`
  (`ScaleQuantumToChar` pour U16 ; `normalized_to_u8` pour F32) ; RGBA : alpha
  ignoré (désassocier si `Premultiplied`) ; CMYK : `UnsupportedColorspace`
  dans la tranche (modèle prêt ; encodage YCCK non testé octet-pour-octet).
- Sortie encodée en mémoire puis écrite une seule fois ; `quality` dans
  `ImageHeader::quality`.
- Feature Cargo : `turbojpeg = { version = "=1.6.0", default-features = false,
  features = ["cmake", "require-simd"] }` ; `turbojpeg-sys = "=1.2.0"` (pin
  direct ; `turbojpeg::raw` est réexporté par `turbojpeg`). `require-simd`
  impose `nasm` au build (échec franc si absent, pas de build SIMD silencieux) ;
  CI installe `cmake`, `nasm`, `gcc`, `make` (`pkg-config` inutile).

### 6.4 PPM/PGM interne

- **Encodage PPM P6 8 bits** : en-tête exact `P6\n{width} {height}\n255\n` +
  RGB 8 bits (ex. 17×13 → 676 octets). Gray → RGB (`[g,g,g]`) ; RGBA → RGB
  (alpha ignoré, couleur désassociée) ; U16 → U8 via `sample::quantize`.
  **Toujours maxval 255** (un PPM 16 bits décoderait en U16 → divergence de
  forme).
- **Décodage P5/P6** (8/16 bits) pour tests internes et hint `.ppm` ;
  validation en-tête sans panic ; bornes de taille.

---

## 7. CLI `magick` / `magick-rs` et contrat harnais

### 7.1 Exécution par le harnais

Pour chaque cas, `CandidateEngine::run` : cwd = `<tmp>/out`, stdin = null,
stdout/stderr capturés (cap 64 MiB chacun), env hérité (aucune variable de
config), argv construit par `build_arguments` :
- sans `command` : `magick <input_absolu> <operations…> <outputs littéraux…>` ;
- avec `command` : `magick <command> <operations…> <input_absolu> <outputs…>`.

Contraintes absolues : écrire **uniquement** les sorties demandées dans le cwd
(tout fichier supplémentaire = `unexpected output file`), aucun fichier partiel
en cas d'erreur, aucun fichier temporaire dans `out/`, pas de lecture stdin,
terminer < 30 s et < 2 GiB, chaque fichier ≤ 64 MiB, total ≤ 256 MiB. Les
chemins d'entrée doivent être imprimés **tels que reçus en argv** (le harnais
masque `<tmp>` par `/work` puis réduit `/work/...` à `<work>/<basename>` — ne
jamais canonicaliser ni reconstruire le chemin).

### 7.2 Forme et parseur

```text
magick [identify] <inputs…> <opérations…> <outputs…>
magick identify -format <fmt> <inputs…>
```

Parseur séquentiel ordonné (manuel, pas clap pour les erreurs) :
1. si `args[1] == "identify"` → sous-commande `identify` ; sinon conversion par
   défaut.
2. Conversion : jetons `-option` reconnus dans l'ordre (`-resize <geom>`,
   `-colorspace <name>`, `-depth <n>`, `-quality <n>`, `-strip`), valeur
   manquante → erreur ; option inconnue `-X` → message IM + aide + exit 1.
   Le premier non-option avant les options = entrée ; le dernier non-option
   après les options = sortie. `magick missing.png out.png` → entrée
   `missing.png`, sortie `out.png`. Une seule entrée/sortie supportée dans la
   tranche (erreur explicite sinon).
3. `identify` : `-format <fmt>` est **requis** en Phase 2 (absence →
   erreur `MissingOptionValue("-format")`, exit 1, stdout vide ; pas de format
   par défaut implicite) et positionnels d'entrée ; sortie par image
   **sans newline ajouté** ; stdout uniquement le format substitué ; stderr
   vide ; exit 0. Spécificateurs : `%m` (format, ex. `PNG`), `%w`, `%h`,
   `%[colorspace]` (`sRGB`, `Gray`…), `%z` (profondeur en bits) ; `%wx%h` se lit
   `%w` + `x` littéral + `%h`. `%z` reflète la profondeur du fichier décodé
   (`Depth`) : `PNG 17x13 sRGB 8` (16 octets) pour l'entrée 8 bits,
   `PNG 17x13 sRGB 16` (17 octets) pour l'entrée 16 bits.
4. Valeurs d'options parsées par `magick-core` (partagées, cf. §4.3) :
   `parse_colorspace` (casse ignorée `Gray`, `LinearGray`, `sRGB`, `RGB`,
   `CMYK` ; nom inconnu → `Error::InvalidOptionValue`) ; `parse_depth` (1..=16) ;
   `parse_quality` (1..=100) ; `ResizeGeometry::from_str` (`N%`, `WxH`,
   `WxH^`, `WxH!`, `Wx`, `xH` ; §4.1). `-strip` : vide profils + propriétés.
   `-depth` : requantise sur le réseau de `depth` bits et met à jour
   `ImageHeader.depth` ; sur stockage F32 : clamp [0,1], NaN→0, ±Inf→0/1,
   réseau `d/(2^d-1)` stocké en f32 (parité IM F32 non revendiquée en Phase 2,
   aucun cas HDRI enregistré). Tout `InvalidOptionValue`/erreur de parsing →
   message provisoire stderr, exit 1, stdout vide.
5. Format de sortie par extension (insensible à la casse) : `.png` → PNG,
   `.ppm`/`.pnm` → PPM P6, `.jpg`/`.jpeg` → JPEG ; extension inconnue →
   `CoderError::UnsupportedFormat { format }` → message provisoire stderr,
   exit 1, aucun fichier (message à figer par enregistrement Tâche 16).
6. Ordre : décoder entièrement l'entrée avant de créer la sortie ; encoder en
   mémoire puis écrire la sortie en une fois. En cas d'erreur, **aucun fichier**
   n'est créé et exit = 1.

### 7.3 Messages de compatibilité verbatim (rulings C, G)

Les quatre messages de la suite `errors` sont le contrat exact (une ligne +
`\n`, préfixe fixe `magick: ` quel que soit le nom du binaire, stdout vide
sauf `unknown-option`, exit 1, aucun fichier) :

| Cas | stderr exact |
|---|---|
| `missing-input` | `magick: unable to open image 'missing.png': No such file or directory @ error/blob.c/OpenBlob/3759.` |
| `unknown-option` | `magick: invalid argument for option -bogus @ error/magick-cli.c/MagickImageCommand/1420.` |
| `truncated-png` | ``magick: insufficient image data in file `<chemin reçu>' @ error/png.c/ReadPNGImage/3998.`` |
| `not-an-image` | ``magick: no decode delegate for this image format `<chemin reçu>' @ error/constitute.c/ReadImageInternal/776.`` |

- Guillemets : `'…'` (apostrophes simples) pour `unable to open image` ;
  `` `…' `` (backtick ouvrant, apostrophe fermante) pour les deux autres.
- Ces chaînes sont des **constantes d'interface** (table `compat.rs`), pas du
  code IM ; aucun code/header IM n'entre dans le dépôt.
- **`unknown-option` émet aussi sur stdout le bloc d'aide IM.** Les enregistrements
  bruts font 18 359 (q8) / 18 360 (q16) / 18 370 (q16-hdri) octets ; après
  masquage des lignes d'identité, les trois donnent **exactement 18 180 octets**
  (sha256 préfixe `ea85486d6d31`). Le candidat émet 6 lignes d'en-tête commençant
  exactement par `Version: ImageMagick `, `Copyright: `,
  `License: https://imagemagick.org`, `Features: `, `Delegates ` /
  `Delegates:`, `Compiler: ` (neutralisées par le masque) puis le corps d'aide
  identique aux 18 180 octets masqués, extrait des enregistrements (constante
  `help.rs`, testée par masquage identique).

### 7.4 Binaires

`magick-cli` déclare deux cibles binaires partageant la même bibliothèque
d'exécution : `magick` (`src/main.rs`) et `magick-rs` (`src/bin/magick-rs.rs`,
fin wrapper). `cargo build --release -p magick-cli` produit
`target/release/magick` **et** `target/release/magick-rs`. Comportement et
préfixe stderr identiques ; le programme n'utilise pas `argv[0]` pour le
préfixe.

---

## 8. Tests, gate, couverture et nouveaux cas

### 8.1 Inspection des sorties enregistrées (rappel)

- `png-rgba-*` : décodé en **RGBA U8** ; `png-gray-to-png` : **Gray U8** ;
  `png-palette-to-png` : **RGB U8** ; `jpeg-*-to-png`/`jpeg-420-resize64` :
  **RGB U8** ; `png-rgba-resize50` : 9×7 **RGBA U8** ; `jpeg-420-resize64`
  (q16) : 64×49 **RGB U8**.
- PPM : `P6\n{17} {13}\n255\n` + RGB 8 bits = 676 octets.
- Les sorties PNM/PNG sont pixel-identiques entre configs, sauf
  `jpeg-420-resize64` (q8 vs q16 : 1 933 octets à ±1 ; q16 vs q16-hdri : 11
  octets à ±1) → gate q16 uniquement pour `jpeg-basic` — et
  `png-rgba-resize50@q8` (41 canaux à ±1 face à un candidat Q16 : voir §8.2 et
  ruling A, seuls les 4 autres cas PNG q8 entrent dans le gate étendu).

### 8.2 Gate et tests négatifs

Commandes de gate (depuis la racine, `compare` résout `suites/<nom>` relatif) :

```sh
cargo build --release -p magick-cli --bin magick-rs
CAND="$PWD/target/release/magick-rs"
for s in png-basic jpeg-basic identify errors; do
  cargo run --locked -p magick-harness -- compare \
    --suite "$s" --config q16 --candidate "$CAND" \
    --report "/tmp/phase2-$s-q16.json"
done
# attendu : exit 0 et passed = 5 / 3 / 1 / 4, divergences=0, unsupported=0, errors=0
```

- Vérifier après exécution que `suites/*/fixtures.json` n'a pas été modifié
  (toute divergence écrit une fixture `open`).
- Gate étendu (non bloquant initial) : mêmes commandes avec `--config q8` et
  `--config q16-hdri` sur `png-basic`, `identify` (1/1), `errors` (4/4).
  Exception vérifiée : en `q8`, `png-rgba-resize50@q8` diverge de ≤1 canal
  (41 canaux à ±1) car IM Q8 arrondit les intermédiaires de resize sur la
  grille u8 alors que le candidat unique Q16 les arrondit en u16 (ruling A) ;
  le gate étendu q8 exécute donc les 4 autres cas PNG (filtres par `case_id`,
  1/1 chacun) et `q16-hdri` exécute les 5/5. **Ne pas lancer `jpeg-basic` hors
  q16 en CI** (échec attendu sur `jpeg-420-resize64`).
- `mrs-harness validate --suites suites` doit toujours afficher
  `validated 5 suite(s), 45 case(s)`.
- Tests négatifs (sur **copies temporaires** de suites, jamais sur les suites
  committées) : candidat scripté qui écrit un fichier en trop → `unexpected
  output file` ; mauvais pixels/type couleur (RGB au lieu de RGBA) → `raster
  shape mismatch` ; `identify` avec `\n` final → divergence stdout ; exit 2 ou
  stderr clap → divergence processus ; fichier partiel sur `truncated-png` →
  divergence file set. Ces tests vivent dans le harnais (Tâche 13), sans
  dépendre du produit.
- Tests unitaires par crate : `magick-core` (types, invariants, quantize,
  conversions, COW, canonical), `magick-coders` (PNG/JPEG/PPM décodage/encodage
  synthétiques, erreurs tronqué/inconnu/limites, parité fixtures q16),
  `magick-ops` (géométrie, resize, colorspace/depth/strip), `magick-cli`
  (`tests/cli.rs` avec `env!("CARGO_BIN_EXE_magick")` et
  `env!("CARGO_BIN_EXE_magick-rs")`, matrice argv des cas, assertions
  stdout/stderr/exit/fichiers, aucun fichier parasite).

### 8.3 Couverture — application du ruling E

Ne pas modifier les règles du harnais (`coverage.rs`, `ALL_CONFIGS`).
Les promotions n'utilisent que des rapports **complets** (tous les cas de la
suite pour la config, sans `--filter`) et **sans divergence** avec
enregistrements hash-vérifiés. Résultat attendu :

- `-identify` : `diff-validé` **si et seulement si** les 3 configs passent
  hash-vérifié. Procédure : exécuter `compare --suite identify --config
  {q8,q16,q16-hdri}` (full suite, candidat unique) → 3 rapports Pass.
- `PNG*` / `JPEG*` : `partial` uniquement (un `Pass` hash-vérifié q16 suffit) ;
  jamais `diff-validé` (variante `encode` manquante dans les enregistrements
  et configs q8/q16-hdri non revendiquées).
- **Contrainte vérifiée du harnais :** `validate_coverage` n'examine que les
  résultats de l'invocation courante ; des `compare --update-coverage`
  séquentiels ne peuvent pas cumuler plusieurs entrées promues (une deuxième
  invocation échoue car les entrées déjà `partial`/`diff-validé` n'ont pas de
  résultat `Pass` dans le nouveau rapport). La procédure sanctionnée combine
  donc les `VerifiedResult` réels issus des rapports complets (`png-basic` q16,
  `jpeg-basic` q16, `identify` q8/q16/q16-hdri ; feature/variant/config/
  fixture_id, verdict `Pass`, `sha256_checked: true`) dans un fichier
  `/tmp/phase2-results.json`, puis applique une seule fois l'outil existant
  `cargo run --locked -p magick-harness --bin coverage-gen -- apply --results
  /tmp/phase2-results.json --coverage inventory/coverage.json` (règles
  inchangées ; sortie attendue `coverage: 529 entries, 2 partial, 1
  diff_validated`).
- `GIF*` reste `not_implemented` ; `errors` sans feature reste exclu ; les
  autres entrées restent `not_implemented`.
- `inventory/coverage.json` est mis à jour uniquement par les outils générateurs,
  jamais édité à la main. Le test
  `harness/tests/coverage.rs::committed_coverage_matches_inventory_and_is_all_not_implemented`
  est adapté dans le même commit que la promotion réelle (assertions : entrées
  = inventaire, `-identify` = `DiffValidated` avec `fixture_ids` dans les 3
  configs, `PNG*`/`JPEG*` = `Partial`, toutes les autres = `NotImplemented`,
  compteurs README cohérents). Aucun contournement.
- README et `docs/phase2-status.md` : mention « Q16 uniquement », définition
  honnête de `partial` (implémentation présente, non diff-validée ; q16
  seulement, variante encode manquante), `diff-validé` limité à `-identify`.

### 8.4 Nouveaux cas (Tâche 16, non bloquante, ruling D)

Aucune fixture n'est fabriquée. Les cas cibles — `-colorspace Gray` sur PNG
RGB/RGBA, encodage JPEG depuis PNG (qualité défaut 92 puis `-quality 80`),
`-depth 8`/`-depth 16`, `-strip` — sont ajoutés pour q8/q16/q16-hdri avec
`feature`/`variant` explicites (`decode`/`encode`) après enregistrement réel.
Commande attendue (Docker + `docker login ghcr.io` avec `packages:read`, le
package `ghcr.io/hermespromox/magick-rs-ref` étant privé) :

```sh
echo "$GHCR_TOKEN" | docker login ghcr.io -u <user> --password-stdin
for c in q8 q16 q16-hdri; do
  cargo run --locked -p magick-harness -- record \
    --suite suites/phase2-extra --config "$c" --engine ref
done
cargo run --locked -p magick-harness -- validate --suites suites
```

Tant que l'enregistrement n'a pas eu lieu, les cas restent documentés dans
`docs/phase2-new-cases.md` (définitions JSON, commandes, mapping feature), ne
sont pas ajoutés à `suites/` (le compte `validate` reste `5 suite(s), 45
case(s)`), et les features correspondantes restent `not_implemented`. Ajouter
ces suites dans un suivi ultérieur modifiera explicitement l'assertion CI
`validated 5 suite(s), 45 case(s)`.

---

## 9. Licence, NOTICE, indépendance

- **Exception Phase 2 (ruling B)** : `turbojpeg = "=1.6.0"` et
  `turbojpeg-sys = "=1.2.0"` (`Unlicense OR MIT`) ; code C libjpeg-turbo 3.1.0
  embarqué sous IJG + Modified BSD-3-Clause (+ Zlib pour SIMD). Exception
  documentée dans `deny.toml` et `docs/license-policy.md` ; version embarquée
  **vérifiée : 3.1.0** (`turbojpeg-sys 1.2.0`), identique au pin
  `docker/ref/sources.lock`.
- `NOTICE` (Tâche 1) ajoute : `This software is based in part on the work of
  the Independent JPEG Group.`, le texte complet Modified BSD 3-Clause
  (D. R. Commander, Viktor Szathmáry) et la notice IJG (`README.ijg`,
  Thomas G. Lane et al.) ; `LICENSE.md` et `README.ijg` de libjpeg-turbo 3.1.0
  sont conservés verbatim dans `docs/licenses/libjpeg-turbo/`.
- Aucun code/header/binaire ImageMagick dans le workspace (sauf `docker/` et
  `reference/` pour la référence de test, non liés). Les chaînes d'erreur
  `@ error/...` sont des constantes d'interface observables (ruling C), pas du
  code IM.
- `zune-jpeg`, `zune-image`, `image` interdits dans `crates/*` ; `image` reste
  harnais/corpus uniquement. Dépendances produit : `png = "=0.18.1"`,
  `turbojpeg*`, `thiserror = "=2.0.21"`, `serde` via `magick-canonical`.

---

## 10. Sécurité, fuzzing, benchmarks

- **Limites et anti-bombe** : contrôle dimensions (`max_width/max_height`,
  défaut 16 384) et allocation (`checked_mul`, budget 256 MiB) **avant**
  allocation dans chaque décodeur ; `png::Limits` calé sur le budget ;
  `Decompressor::set_max_memory` ; aucun panic sur données malformées (pas
  d'`unwrap` sur entrées non fiables, pas de slice non vérifiée).
- **Tests de régression** : fixtures d'erreur (`truncated.png`,
  `not-an-image/image.bin`) via CLI ; tests `malformed.rs` sur PNG/JPEG tronqués
  et en-têtes aux dimensions délirantes ; `Image::validate` sans panic.
- **Fuzzing** (workspace `fuzz/`, nightly épinglé `nightly-2026-12-18`,
  cargo-fuzz 0.13.1) : nouvelles cibles `decode_png`, `decode_jpeg`,
  `cli_parse` (ou `image_validate`) appelant les parseurs produit avec limites
  réduites ; smoke 60 s chacune en CI `fuzz-bench.yml` ; filtres de chemins
  élargis à `crates/**`.
- **Benchmarks criterion produit** (`criterion = "=0.5.1"`, dev-dependencies
  des crates produit, pas du harnais) :
  - `magick-coders` : `decode_png`, `encode_png`, `decode_jpeg`, `encode_jpeg`
    sur 1920×1080 et 4000×4000 (images synthétiques déterministes LCG) ;
  - `magick-ops` : `resize_im_50pct` (1920×1080→960×540, 4000×4000→2000×2000 ;
    nom exact reflétant le filtre IM sélectionné — Mitchell sur RGBA/alpha et
    agrandissement, Lanczos sur RGB downscale — et non « lanczos » en dur),
    `colorspace_gray`.
  - Les jobs CI `fuzz-smoke`, `bench`, `bench-compile` de `fuzz-bench.yml`
    installent `cmake`, `nasm`, `gcc`, `make` (build `turbojpeg` vendor avec
    `require-simd`).
  - Script `bench/phase2_ref_ratio.sh` : ratio temps/RSS vs conteneur de
    référence épinglé (`/usr/bin/time -v`), résultats JSON versionnés dans
    `bench/baselines/` (tendance, pas de seuil bloquant ; toute régression
    > 10 % est signalée, cf. spec Phase 1 §5.5) ; exécution Docker optionnelle
    (`workflow_dispatch`), non requise en CI par défaut.
  - `bench/README.md` mis à jour (benches produit, fuzz, ratio).

---

## 11. Phase 2 vs différé (sans réduction de périmètre)

### Livré dans la tranche (P0/P1)

1. `magick-canonical` extrait, harnais compatible, tests Phase 1 inchangés.
2. `magick-core` complet : géométrie, échantillons/Depth/quantize, canaux,
   colorspace/alpha, `Pixel`, `PixelCache`/`MemoryCache`/COW/`Storage`,
   `Image`/`ImageHeader`/`Sequence`/`Metadata`, `Limits`/`CachePolicy`,
   erreurs, conversions, `validate`, projection canonique.
3. `magick-coders` : PNG décodage/encodage (`png 0.18.1`), JPEG
   décodage/encodage (`turbojpeg`/libjpeg-turbo 3.1.0), PPM P6/P5.
4. `magick-ops` : `resize` IM exact (0 écart), `colorspace`, `depth`, `strip`.
5. `magick-cli` : parseur ordonné, `identify`/`-format`, messages verbatim +
   bloc d'aide, pipeline, bins `magick` + `magick-rs`.
6. Gate CI Phase 2 (q16 bloquant, étendu non bloquant), tests négatifs,
   couverture ruling E, docs/README.
7. Benches criterion, smoke fuzz/tests de régression, `bench/README.md`.
8. Documentation des nouveaux cas + commande `record` (Tâche 16, non bloquante).

### Sous-lot P2 (encore Phase 2, après le gate)

- `TiledCache<S>` + `FileBackend<S>` (`CachePolicy::Spill`, option `mmap`
  derrière feature `memmap2`) avec budget mémoire/disque et test « image >
  RAM » (budget mémoire constant sur clone COW).
- Chemins streaming lignes/fichier pour les codecs (images > RAM) sans
  matérialiser `to_canonical`.
- Extraction brute des métadonnées PNG/JPEG (ICC/EXIF/XMP/IPTC/COM) et
  round-trip profils ; extension du harnais `ComparisonMode::Metadata` et
  comparaison différentielle métadonnées.
- `ImageClass::Pseudo` + colormap (palette) et règle de sélection de filtre
  `PseudoClass` pour palette **sans alpha** en réduction (notre expansion
  palette en `DirectClass` ferait choisir Lanczos au lieu de Mitchell ; aucun
  cas du gate n'est concerné, voir §4.10).
- Nouveaux cas enregistrés (Tâche 16) et promotions de couverture associées.
- `fast_image_resize` éventuellement comme accélérateur **seulement** pour les
  filtres dont l'équivalence IM est prouvée par vecteurs ; sinon convolution IM
  reste la référence.

### Divergences connues et documentées (hors gate)

- **JPEG tronqué baseline** : IM accepte un baseline tronqué (`exit 0` +
  warnings) alors que le produit est strict (erreur, exit 1, aucune sortie).
  Un cas tronqué progressif (`expected_exit: 1`) reste compatible ; ne pas
  ajouter de fixture baseline tronquée attendant `exit 0` (spike JPEG §5).
- **`-resize` palette sans alpha en réduction** : Mitchell (IM `PseudoClass`)
  vs Lanczos (candidat `DirectClass`), traité en P2 (§4.10).

### Différé explicitement (hors Phase 2)

- Espaces Lab, XYZ, HSB, YCbCr, CMY, scRGB et conversions associées ;
  gestion couleur par profils ICC (LCMS/moxcms) ; `ColorTransform` reste un
  point d'extension.
- Extraction structurée EXIF/IPTC/XMP (`exif:*`), `-auto-orient`.
- Canaux méta, masques lecture/écriture/composite actifs (types prêts).
- GIF/APNG animés, TIFF, WebP, autres formats ; `magick-abi` (Phase 3).
- SIMD/parallélisme, pool de threads, cache mmap persistant, compression de
  tuiles.
- Binaires Q8/Q16-HDRI séparés (configuration quantique du moteur, Phase 3+).

---

## 12. Critères de sortie de la Phase 2

1. `cargo build --release -p magick-cli` produit `target/release/magick-rs` et
   `target/release/magick`.
2. `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
   `cargo test --workspace`, `cargo deny check licenses` passent.
3. `mrs-harness validate --suites suites` → `validated 5 suite(s), 45 case(s)`
   (inchangé).
4. Gate `compare --config q16 --candidate target/release/magick-rs` :
   `png-basic` 5/5, `jpeg-basic` 3/3, `identify` 1/1, `errors` 4/4 ; exit 0 ;
   `divergences=0`, `unsupported=0`, `errors=0` ; aucune fixture ouverte créée.
5. Gate étendu vérifié et documenté : `png-basic`, `identify`, `errors` passent
   aussi en `q8` et `q16-hdri` ; `jpeg-basic` documenté « q16 uniquement »
   (`jpeg-420-resize64` diverge ≤1 hors q16).
6. Aucun fichier parasite ni partiel ; limites harnais respectées (30 s, 2 GiB,
   64 MiB/fichier, 256 MiB total) ; messages d'erreur et bloc d'aide exacts.
7. Resize IM exact à 0 écart sur `png-rgba-resize50@q16` et
   `jpeg-420-resize64@q16` (Mitchell + alpha pondéré + règles Q16 du spike,
   sans tolérance ni override).
8. Couverture mise à jour selon ruling E (`-identify` `diff-validé` si 3 configs
   Pass ; `PNG*`/`JPEG*` `partial` ; le reste inchangé), test `coverage.rs`
   adapté explicitement, README + `docs/phase2-status.md` à jour, `NOTICE` et
   `docs/license-policy.md` portent l'exception/attribution libjpeg-turbo.
9. Modèle `magick-core` couvre les 7 exigences non négociables (multicanaux,
   séquences, CMYK, HDRI, profondeurs, métadonnées, cache lignes/régions > RAM)
   avec tests d'invariants et interfaces spill/tiled gelées/documentées.
10. Benches criterion produit compilent/tournent, `bench/README.md` et
    `bench/phase2_ref_ratio.sh` livrés ; smoke fuzz ou tests de régression
    ciblés verts ; nouveaux cas documentés avec commande `record` (non
    bloquant, aucune fixture fabriquée).

