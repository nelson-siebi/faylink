# Spécification & Architecture — Téléchargeur Universel (Projet Indépendant)

> **Vision :** Construire un gestionnaire de téléchargement **open/indépendant, ultra-rapide, cross-platform et non intrusif**, capable de rivaliser avec IDM et de le dépasser grâce à une architecture modulaire, un moteur anti-saturation (*bufferbloat-free*), des extensions universelles et une intégration native avec **Chrono Browser** ainsi que tout autre écosystème tiers.

---

## 1. Faisabilité & Positionnement

### Est-ce techniquement faisable ?
**Oui, à 100 %.** Toutes les briques nécessaires sont matures, standardisées et disponibles en open source :
* Les protocoles réseau (`HTTP/1.1`, `HTTP/2`, `HTTP/3`, `Range requests`, `HLS`, `DASH`, `BitTorrent`).
* Les moteurs de concurrence performants (**Rust + Tokio** ou **Go**).
* Les APIs d'extensions navigateurs (**Manifest V3** + *Native Messaging* / serveur local sécurisé).
* Le traitement multimédia (**FFmpeg**).

### Ce qui différencie ce projet d'IDM
| Critère | IDM (Classique) | Notre Téléchargeur Universel |
| :--- | :--- | :--- |
| **Plateformes** | Windows uniquement | Windows, Linux, macOS (+ pont mobile) |
| **Interface** | Datée | Moderne, légère (Tauri / web UI) |
| **Segmentation** | Dynamique | **Dynamique + adaptative au réseau** |
| **Protection du réseau** | Limiteur manuel basique | **Anti-saturation intelligent (Token Bucket global)** |
| **Navigateurs** | Extension propriétaire | **Extension universelle Manifest V3 (Chrome, Edge, Firefox, Chrono Browser)** |
| **Protocoles** | HTTP/HTTPS/FTP | HTTP(S), HLS/DASH (FFmpeg), FTP, et option BitTorrent/Magnet |
| **Architecture** | Monolithe fermé | **Indépendant & Multi-écosystèmes** (CLI / Daemon / GUI / SDK / Bindings natifs) |

---

## 2. Architecture Globale & Multi-Écosystèmes

Le projet repose sur une **séparation stricte** entre le moteur (*Core Engine*) et les clients. Le Core ne contient aucune logique d'interface : il expose un contrat clair permettant à n'importe quel écosystème de l'utiliser.

```text
[ Extensions Navigateurs ]   [ CLI / Scripts / Bots ]   [ App Mobile / Chrono ]
 (Chrome, Edge, Firefox,        (JSON-RPC / HTTP)         (Bindings FFI/UniFFI
     Chrono Browser)                                       ou Contrôle Distant)
            │                           │                           │
            ▼ (Native Messaging / WS)   ▼                           ▼
┌───────────────────────────────────────────────────────────────────────────┐
│                      CORE ENGINE (Daemon Rust / Go)                       │
│  • Segmentation dynamique          • Token Bucket global                  │
│  • Détecteur MIME / Flux           • File d'attente & Scheduler           │
│  • Reprise HTTP Range / ETag       • Vérification Hash SHA-256            │
│  • API REST / WebSocket sécurisée  • Bibliothèque native (FFI / .so / .a) │
└───────────────────┬───────────────────────────────────────┬───────────────┘
                    │                                       │
                    ▼                                       ▼
            [ Base SQLite ]                           [ FFmpeg ]
      (État segments, historique,              (Assemblage audio/vidéo
       reprise après crash)                     HLS .m3u8 / DASH .mpd)
                    ▲
                    │
           [ Interface Desktop ]
              (Tauri + UI Web)
```

### Modes d'intégration dans différents écosystèmes
1. **Application Desktop autonome (Windows, Linux, macOS) :** l'interface Tauri embarque le Core et ajoute la gestion visuelle des files d'attente et le mode arrière-plan.
2. **Extensions navigateurs (Chrome, Edge, Firefox, Chrono Browser) :** l'extension ne télécharge rien elle-même ; elle détecte les liens/flux et les transmet au Core via API locale ou *Native Messaging*.
3. **Applications mobiles & Chrono Browser (intégration native) :** en compilant le Core (**Rust**) en bibliothèque native (`.so` / `.a` via **UniFFI** ou FFI), il peut être intégré directement au sein de Chrono Browser ou d'une app Android/iOS dédiée.
4. **CLI, scripts et automatisations (bots, serveurs, IDE) :** pilotage *headless* complet via ligne de commande ou requêtes HTTP/JSON-RPC pour automatiser des téléchargements.
5. **Contrôle à distance (multi-appareils) :** un téléphone ou un tableau de bord web peut envoyer un lien à l'instance PC/serveur pour déclencher et suivre un téléchargement à distance.

### Règle d'or & Contrat d'API (Core ↔ Clients)
* **Le Core gère uniquement :** segmentation dynamique, HTTP Range, *Token Bucket*, reprise, fusion FFmpeg et persistance SQLite.
* **Les clients dialoguent via un contrat standardisé :**
  * **Commandes (REST / JSON-RPC) :** `add_task`, `pause_task`, `resume_task`, `cancel_task`, `set_speed_limit`, `list_tasks`.
  * **Événements temps réel (WebSocket) :** `progress_update` (vitesse, ETA, état de chaque segment), `task_completed`, `task_error`.

---

## 3. Le Moteur de Téléchargement Ultra-Rapide

### A. Segmentation dynamique à la volée (le secret d'IDM)
Au lieu de couper un fichier une fois pour toutes en $N$ parties fixes :
1. Le moteur envoie une requête `HEAD` (ou `GET` avec `Range: bytes=0-0`) pour vérifier la taille totale, `Accept-Ranges: bytes`, l'`ETag` et `Last-Modified`.
2. Il démarre le téléchargement et ouvre progressivement des connexions (ex. 2 → 4 → 8 selon le mode choisi).
3. Dès qu'un segment $A$ se termine, le moteur cherche le **segment actif ayant le plus d'octets restants** ($B$).
4. Si le reste de $B$ est supérieur à un seuil minimal (ex. `2 Mo`), il coupe $B$ en deux à la volée et assigne la seconde moitié à la connexion libérée.
5. **Résultat :** toutes les connexions travaillent jusqu'à la dernière seconde, sans temps mort en fin de téléchargement.

### B. Moteur anti-saturation (Corriger le problème mobile / Wi-Fi)
Pour éviter que le téléchargement ne paralyse les autres applications (*bufferbloat*) :
* **Limiteur de débit global (*Token Bucket*) :** un budget d'octets/seconde partagé entre **toutes** les trames et **tous** les téléchargements actifs.
* **Profils prédéfinis :**
  * *Équilibré (Défaut) :* plafonne légèrement le débit (ex. 70–80 % de la capacité détectée) et limite à **4 trames** pour garder la latence basse.
  * *Arrière-plan :* passe automatiquement à **2 trames** quand l'app perd le focus.
  * *Turbo :* **8 trames** (ou plus) sans plafond, idéal la nuit ou en Ethernet.
* **Pool global de connexions :** limite le nombre total de connexions TCP simultanées si plusieurs fichiers sont lancés en parallèle (ex. 2 fichiers × 4 trames max).

### C. Fiabilité & Reprise après coupure
* Sauvegarde périodique de la carte des segments (`start`, `end`, `downloaded`, `status`) dans **SQLite**.
* Pré-allocation ou écriture par offsets (`pwrite` / `SeekFrom::Start`) pour éviter de tout réassembler à la fin si le fichier est énorme.
* Vérification systématique de l'`ETag` lors de la reprise pour éviter de corrompre un fichier modifié côté serveur.

---

## 4. Système de Détection (Liens, Fichiers & Flux)

Pour que l'outil capture proprement ce que l'utilisateur veut télécharger :

1. **Détection par en-têtes HTTP (`Content-Disposition` & `Content-Type`) :**
   * Capture automatique des fichiers volumineux ou des types configurables (`.zip`, `.iso`, `.exe`, `.apk`, `.mp4`, `.mkv`, `.pdf`, `.tar.gz`, etc.).
2. **Détection de flux vidéo/audio (sniffer non-DRM) :**
   * Analyse les requêtes réseau dans l'extension pour repérer les manifestes **HLS (`.m3u8`)** et **DASH (`.mpd`)**.
   * Propose un petit bouton discret *"Télécharger (qualité au choix : 1080p, 720p, audio seul)"*.
   * Transmet le manifeste au moteur local, qui télécharge les segments et lance **FFmpeg** pour fusionner proprement en `.mp4` ou `.mkv`.
   * *Cadre strict :* ne contourne aucun DRM (Widevine, FairPlay, etc.).
3. **Transmission du contexte complet (très important) :**
   * L'extension n'envoie pas seulement l'URL. Elle transmet aussi : `Cookies`, `User-Agent`, `Referer`, `Authorization` (si présent) et le nom de fichier suggéré.
   * Cela garantit que les téléchargements authentifiés ou protégés contre le hotlink fonctionnent comme dans le navigateur.
4. **Détecteur de presse-papiers (optionnel) :**
   * Surveille les liens copiés correspondant à des extensions de fichiers ou des URLs compatibles et propose d'ajouter la tâche en un clic.

---

## 5. Extensions Navigateurs & Intégration Chrono Browser

* **Extension universelle (Manifest V3) :**
  * Une seule base de code compatible **Chrome, Edge, Brave, Opera, Firefox** et **Chrono Browser**.
* **Protocole de communication local sécurisé :**
  * **Option 1 (Desktop) :** *Native Messaging* (standard des navigateurs, zéro port réseau exposé).
  * **Option 2 (Universelle / Chrono Browser) :** Serveur HTTP/WebSocket local sur `127.0.0.1` protégé par un **jeton d'authentification généré à l'installation** (pour empêcher un site web quelconque d'injecter de faux téléchargements).
* **Intégration directe dans Chrono Browser :**
  * Soit via l'extension universelle (si Chrono Browser charge des extensions Manifest V3).
  * Soit via le **connecteur natif (FFI / UniFFI)** permettant d'utiliser le moteur directement en mode *headless* sur mobile/desktop.

---

## 6. Fonctionnalités "Plus que IDM"

* **Catégories & tri automatique :** rangement par type (Vidéos, Logiciels, Archives, Documents, Musique).
* **Files d'attente intelligentes & planification :** téléchargement programmé la nuit, limite de bande passante par plage horaire, mise en veille/arrêt du PC à la fin.
* **Vérification d'intégrité intégrée :** calcul et comparaison de checksums (`MD5`, `SHA-256`).
* **Support multi-protocoles modulaire :** HTTP/HTTPS/FTP dans le cœur, plugin optionnel pour **BitTorrent / Magnet**.
* **Gestion des proxies & DNS personnalisés :** HTTP/SOCKS5 par téléchargement ou globalement.
* **API & CLI développeur :** utilisable en ligne de commande pour automatiser des téléchargements dans des scripts.

---

## 7. Stack Technique Recommandée

* **Cœur (Engine) :** **Rust** (`tokio`, `reqwest`, `rusqlite`) — ultra-rapide, sûr en mémoire, binaire unique et facilement compilable en bibliothèque native (UniFFI) pour mobile/Chrono Browser. *(Alternative plus rapide à prototyper : **Go**.)*
* **Interface Desktop :** **Tauri** (léger, cross-platform, interface HTML/CSS/JS ou React moderne).
* **Extension :** TypeScript + WebExtensions API (**Manifest V3**).
* **Multimédia :** binaire **FFmpeg** piloté en sous-processus.

---

## 8. Feuille de Route (MVP → V3)

1. **Phase 1 — Le Moteur (CLI) :**
   * Téléchargement HTTP/HTTPS avec **segmentation dynamique**.
   * Reprise sur interruption (`Range` + `ETag` + `SQLite`).
   * Limiteur de débit global **Token Bucket** + profils anti-saturation.
2. **Phase 2 — L'Application Desktop & API :**
   * Interface **Tauri** (liste des tâches, vitesse en temps réel, graphe de segments, pause/reprise, paramètres de catégories).
   * API locale REST/WebSocket sécurisée sur `127.0.0.1` + *Native Messaging*.
3. **Phase 3 — L'Extension Universelle & Chrono Browser :**
   * Interception des téléchargements + envoi des headers/cookies.
   * Test et adaptation directe pour **Chrono Browser** (extension et/ou binding natif).
4. **Phase 4 — Le Multimédia & Les Fonctions Pro :**
   * Détecteur de flux `.m3u8` / `.mpd` + intégration **FFmpeg**.
   * Planificateur, file d'attente, hash SHA-256, support proxies et contrôle à distance.