# Téléchargeur Universel — Cahier des charges et architecture V2

**Statut :** spécification de référence pour le développement, non implémentée.  
**Date :** 31 décembre 2026.  
**Nom de travail :** Universal Downloader (nom commercial à définir).  
**Origine :** révision du cahier des charges V1 élaboré avec Gemini et des recommandations validées lors de son analyse.

## 1. Vision et périmètre

Construire une infrastructure de téléchargement indépendante, rapide, fiable, multiplateforme, non intrusive et extensible, capable de concurrencer IDM, aria2 et Free Download Manager sur des critères mesurables. Le moteur doit être utilisable seul, embarqué dans Chrono Browser, piloté par un CLI ou SDK, ou exécuté sur un serveur. Nelsius Cloud et Nelsius ID sont des intégrations facultatives, jamais des prérequis. Aucun compte ni télémétrie obligatoire pour un téléchargement local.

Priorités : intégrité des données, sécurité, débit utile, faible latence pour les autres applications, faible consommation de ressources, simplicité d'utilisation. Aucun débit supérieur aux limites physiques ou imposées par la source n'est garanti. Le produit ne contourne ni DRM ni restrictions d'accès.

Cibles : Windows, Linux, macOS ; Android puis étude iOS. Les contraintes de suspension, stockage et permissions mobiles doivent être validées par plateforme. HTTP/HTTPS d'abord ; HLS/DASH non DRM, FTP/FTPS et BitTorrent/Magnet ensuite, par adaptateurs. HTTP/3 expérimental avant activation générale.

## 2. Principes d'architecture

- Rust stable, workspace Cargo, monolithe modulaire au départ ; pas de microservices locaux inutiles.
- Domaine indépendant de Tokio, SQLite, FFmpeg, Tauri et du transport API autant que possible ; dépendances dirigées vers les contrats.
- Configuration typée, validée et versionnée ; valeurs par défaut documentées, aucune politique réseau ou URL de service dispersée dans le code. Les invariants de sécurité ne sont pas désactivables par configuration ordinaire.
- Pas de dépendance obligatoire à un service externe. Interfaces et adaptateurs substituables ; injection explicite au point de composition.
- Flux bornés, backpressure, annulation coopérative, pas de chargement intégral des fichiers en mémoire.
- Extraction d'un module vers un dépôt ou service distinct seulement si son contrat est stable, ses tests autonomes et son besoin de réutilisation ou d'isolation démontré.

```mermaid
flowchart TD
  UI[Desktop / Mobile / Chrono / CLI / SDK] --> G[API locale ou bindings natifs]
  G --> E[Orchestrateur de tâches]
  E --> S[Scheduler]
  E --> P[Planificateur de segments]
  E --> A[Adaptateurs protocoles]
  E --> D[Stockage et checkpoints]
  S --> N[Contrôleur réseau]
  A --> N
  A --> D
  E --> M[Pipeline multimédia optionnel]
  E --> V[Événements et observabilité]
  G --> C[Politique de sécurité et secrets]
  D --> DB[(SQLite + fichiers partiels)]
```

## 3. Modules et responsabilités

| Module | Responsabilité | Contrat principal | Extraction possible |
|---|---|---|---|
| domain | Identifiants, états, erreurs, invariants | Task, Segment, Source | Bibliothèque partagée |
| contracts | Ports et schémas versionnés | ProtocolAdapter, Storage, NetworkPolicy | SDK |
| engine | Orchestration et transitions | EngineHandle | Oui |
| scheduler | Priorités, quotas, équité, horaires | SchedulerPolicy | Oui |
| segment | Allocation et redistribution des plages | SegmentPlanner | Avec moteur initialement |
| network | Mesures, pacing, budgets et concurrence | NetworkController | Oui, priorité haute |
| storage | Écritures positionnelles, durabilité, reprise | StorageBackend, CheckpointStore | Oui |
| protocol-http | HTTP/1.1, HTTP/2, Range, redirections | ProtocolAdapter | Adaptateur |
| protocol-* | FTP/FTPS, BitTorrent et futurs protocoles | ProtocolAdapter | Adaptateurs optionnels |
| media | Manifestes, pistes, assemblage, FFmpeg | MediaPipeline | Oui, priorité haute |
| security | Secrets, permissions, validation des entrées | SecretStore, AccessPolicy | Bibliothèque |
| daemon | Processus autonome, API et IPC | API v1 | Oui |
| browser-bridge | Capture et transmission consentie | BrowserConnector | Oui |
| remote-gateway | Appairage et contrôle distant | RemoteControl | Service optionnel |
| telemetry | Événements, métriques et logs locaux | EventSink | Bibliothèque |

Le moteur ne dépend pas directement de SQLite ou FFmpeg ; les implémentations concrètes sont assemblées dans les applications. Le contrôleur réseau ne connaît ni les interfaces graphiques ni les comptes Nelsius.

## 4. Contrats internes

Les signatures suivantes sont conceptuelles ; elles devront être formalisées en Rust et testées avant stabilisation.

```rust
trait ProtocolAdapter {
    async fn probe(&self, source: SourceRef) -> Result<SourceMetadata, DownloadError>;
    async fn open(&self, request: TransferRequest) -> Result<ByteStream, DownloadError>;
}
trait SegmentPlanner {
    fn plan(&mut self, snapshot: TransferSnapshot) -> Result<TransferPlan, DownloadError>;
}
trait NetworkController {
    fn observe(&mut self, sample: NetworkSample);
    fn budget(&self, scope: BudgetScope) -> TransferBudget;
}
trait CheckpointStore {
    async fn commit(&self, checkpoint: DurableCheckpoint) -> Result<(), DownloadError>;
    async fn recover(&self, task: TaskId) -> Result<RecoveryState, DownloadError>;
}
```

Les types sont des contrats de domaine, non des types propres à un client HTTP. Pour les adaptateurs dynamiques, utiliser une interface object-safe adaptée (futures boxed ou mécanisme équivalent) ; ne pas supposer que les traits async ci-dessus sont directement utilisables comme trait objects. Toute opération longue reçoit un mécanisme d'annulation. Les erreurs sont typées : réseau transitoire, source modifiée, authentification expirée, quota, disque plein, permission, intégrité, protocole non supporté, annulation.

## 5. Cycle de vie des tâches

`queued → probing → downloading → verifying → finalizing → completed`.

États complémentaires : `pausing`, `paused`, `retry_wait`, `needs_auth`, `needs_source`, `failed`, `canceled`, `recovering`. Les transitions sont validées par le domaine ; un état terminal ne peut pas redevenir actif sans opération explicite de relance. Pause et annulation sont idempotentes ; pause attend l'arrêt des workers et un checkpoint durable. Annulation conserve ou supprime les données partielles selon une politique explicite. Une tâche possède un identifiant stable, une révision monotone, une source, une destination, une politique de priorité et un état durable.

## 6. Moteur HTTP et segmentation

1. Sonder via HEAD si utile, puis GET Range bytes=0-0 si nécessaire ; HEAD et Accept-Ranges seuls ne prouvent pas le support des plages.
2. Vérifier le statut 206, Content-Range, longueur et identité de représentation. Demander une représentation sans compression de transport pour les plages lorsque nécessaire.
3. En cas de réponse 200 à une requête Range, ne jamais écrire le corps à un offset arbitraire ; basculer proprement vers un flux séquentiel, avec réinitialisation si nécessaire.
4. Attribuer des plages demi-ouvertes [start,end) sans chevauchement ; convertir explicitement vers les bornes inclusives HTTP. Taille inconnue : téléchargement séquentiel jusqu'à EOF.
5. Augmenter ou réduire la concurrence selon le débit marginal, RTT, erreurs, capacité disque, budget global et limites par origine. HTTP/2 multiplexe des flux : distinguer connexions et requêtes concurrentes.
6. Redistribuer le travail par leases et générations : arrêter ou borner le worker initial avant de réattribuer une plage ; rejeter toute écriture tardive. Pas de duplication ni de trous.
7. Respecter Retry-After, 429/503, backoff exponentiel avec jitter, limites de tentatives et politiques serveur. Les redirections sont bornées et les secrets ne suivent pas une origine différente par défaut.

Multi-source (ultérieur) : utiliser uniquement des miroirs représentant les mêmes octets, validés par métadonnées fiables et idéalement hash attendu ou hashes de morceaux. Ne pas fusionner des sources dont l'identité est incertaine.

## 7. Contrôleur réseau adaptatif

Le Token Bucket global limite le débit ; il ne garantit pas l'absence de bufferbloat. Ajouter des budgets hiérarchiques (global, origine, tâche), un pacing, une estimation lissée du débit et une boucle de contrôle avec hystérésis. Mesurer RTT de référence et RTT sous charge, erreurs, débit marginal et pression des files d'écriture. Réduire le budget en cas de congestion persistante, puis augmenter prudemment après stabilisation. Les mesures sont locales et les sondes externes éventuelles nécessitent un consentement.

Profils : équilibré (latence prioritaire), turbo (débit prioritaire, limites serveur conservées), arrière-plan (budget réduit configurable), personnalisé (plafonds et horaires). Le focus de l'interface ne détermine pas à lui seul le budget. Un contrôleur utilisateur ne maîtrise pas les files du routeur ni le trafic des autres appareils ; présenter l'anti-saturation comme un objectif mesuré.

Paramètres initiaux expérimentaux : concurrence par origine 1–8, seuil de découpage 2 MiB, fenêtre de mesure 2 s ; tous ajustables, non contractuels. Éviter une IA lourde : commencer par des heuristiques déterministes et des statistiques locales, puis évaluer des politiques plus avancées sur traces reproductibles.

## 8. Stockage, intégrité et reprise

SQLite conserve tâches, sources sans secrets, segments, checkpoints, révisions et historique. Fichiers partiels sur le même volume que la destination finale, noms temporaires sûrs, écritures positionnelles bornées. Un seul propriétaire d'écriture par plage. Préallocation facultative selon plateforme et espace disponible.

Ordre de durabilité : écrire les octets → synchroniser les données concernées → valider le checkpoint SQLite → publier la progression durable. Après crash, reprendre uniquement les plages durablement validées ; les octets non validés sont retéléchargés. Configurer SQLite WAL et synchronisation adaptée ; tester la résistance réelle aux coupures. La finalisation vérifie couverture, taille et hash attendu si disponible, puis renomme atomiquement lorsque le système le permet. Réconcilier au démarrage les crashs entre renommage et mise à jour de la base.

Utiliser ETag fort et If-Range pour la reprise HTTP ; Last-Modified seulement selon une politique conservatrice. Sans validateur fiable, privilégier le redémarrage plutôt qu'une fusion potentiellement corrompue. Une URL renouvelée doit représenter le même contenu. SHA-256 pour l'intégrité ; MD5 uniquement pour compatibilité, pas comme preuve cryptographique. Un hash calculé sans référence de confiance n'authentifie pas le fichier.

Gérer disque plein, déconnexion du volume, collision de noms, chemins réservés, permissions, liens symboliques et fichiers modifiés extérieurement. Aucun écrasement silencieux.

## 9. API, IPC et SDK

API versionnée `/v1`, schémas OpenAPI/JSON Schema, SDK générés lorsque pertinent. Native Messaging pour extensions desktop ; socket Unix ou named pipe avec ACL pour IPC local lorsque possible ; HTTP/WebSocket loopback en option, désactivable. Les bindings UniFFI exposent des opérations de haut niveau et des événements, pas les détails des workers.

| Méthode | Route | Effet |
|---|---|---|
| POST | /v1/tasks | Ajouter une tâche, clé d'idempotence |
| GET | /v1/tasks | Liste paginée et filtrable |
| GET | /v1/tasks/{id} | État et progression |
| POST | /v1/tasks/{id}/pause | Pause |
| POST | /v1/tasks/{id}/resume | Reprise |
| POST | /v1/tasks/{id}/cancel | Annulation |
| POST | /v1/tasks/{id}/source | Renouvellement autorisé de source |
| PATCH | /v1/tasks/{id} | Priorité et limites |
| GET/PATCH | /v1/settings | Configuration validée |
| GET | /v1/health | Santé minimale, sans secrets |
| WS | /v1/events | Événements et resynchronisation |

Exemple d'ajout :

```json
{"source":{"url":"https://example.org/file.zip"},"destination":{"directory_id":"downloads"},"priority":"normal","expected_sha256":null}
```

Réponse 202 avec task_id, state et revision. Les événements incluent event_id, task_id, revision, timestamp, type et payload. Progression : octets reçus et durables, taille éventuellement inconnue, débit lissé, ETA éventuellement inconnue. Les clients récupèrent un snapshot après reconnexion ou perte d'événements. Files d'événements bornées, progression coalescée ; transitions importantes persistées. Erreurs API structurées et sans secrets. Les commandes concurrentes utilisent révisions ou sérialisation par tâche.

## 10. Sécurité et confidentialité

Menaces : sites web malveillants ciblant localhost, vol de cookies, SSRF sur serveur distant, traversée de chemins, plugins compromis, fichiers malveillants, abus de ressources et mises à jour compromises.

- Authentifier chaque client local, vérifier Origin/Host lorsque applicable, protéger contre CSRF et DNS rebinding, CORS restrictif, jetons aléatoires révocables, ACL système et quotas. Loopback seul ne suffit pas.
- Transmettre uniquement les cookies/en-têtes nécessaires au téléchargement explicitement autorisé ; permissions par domaine, durée limitée, stockage dans le coffre OS si nécessaire. Jamais de secrets dans SQLite ordinaire, logs, télémétrie ou cloud par défaut.
- En mode distant, refuser par défaut les destinations privées, loopback, link-local et métadonnées cloud ; contrôler résolution DNS et redirections à chaque étape, isoler les sorties réseau. Les usages LAN locaux sont une politique distincte.
- Valider noms et destinations, interdire les sorties hors répertoires autorisés, protéger contre symlinks et courses de fichiers. Pas d'exécution automatique des téléchargements.
- FFmpeg lancé sans shell, arguments contrôlés, quotas et isolation lorsque disponible. Manifestes et playlists non fiables : limiter taille, profondeur, protocoles et redirections.
- Plugins avec capacités minimales, limites mémoire/temps et permissions explicites ; WebAssembly à évaluer, pas de chargement natif arbitraire par défaut.
- Builds et mises à jour signés, vérification de signature, SBOM, audit des dépendances, gestion des vulnérabilités et politique de divulgation.
- Télémétrie locale par défaut, export volontaire et expurgé ; historique effaçable.

## 11. Navigateurs, mobile et multimédia

Base TypeScript WebExtensions commune avec adaptateurs et manifestes spécifiques Chromium/Firefox. Ne pas présumer une compatibilité Manifest V3 identique. Capture via API de téléchargements, menus contextuels et observation autorisée des requêtes ; demander confirmation avant transfert, éviter les doublons, conserver le téléchargement natif si le moteur est indisponible. Détection Content-Disposition/MIME et presse-papiers facultatif, désactivé par défaut. Les URL blob, flux générés côté client et sessions particulières nécessitent des connecteurs dédiés ou un fallback explicite.

Chrono Browser : privilégier un contrat natif stable si son architecture le permet, sinon bridge ; aucune dépendance au dépôt Chrono dans le moteur. Android : service de premier plan ou mécanisme système approprié, notification, stockage scoped, reprise après arrêt ; iOS : étudier les transferts de fond autorisés par le système, sans promettre une exécution continue arbitraire.

HLS/DASH non DRM : analyser manifestes, sélectionner qualité et pistes audio/sous-titres, télécharger segments, gérer discontinuités et plages, puis remuxer via FFmpeg sans réencodage lorsque possible. Live et VOD sont des cas distincts ; live reporté après VOD. Aucun contournement DRM. Respecter les droits et autorisations de téléchargement. Vérifier licences FFmpeg et codecs avant distribution.

## 12. Expérience utilisateur et intégrations

Desktop Tauri : file d'attente, recherche, catégories configurables, détails des segments, débit/ETA, pause/reprise, notifications, planification, proxies HTTP/SOCKS5 et DNS personnalisés lorsque supportés. Interface accessible, responsive, clavier, thèmes, traductions et erreurs actionnables. Fermeture de fenêtre distincte de l'arrêt du daemon. Actions de mise en veille/arrêt uniquement sur consentement explicite.

Contrôle distant optionnel : appairage explicite, révocation, TLS, permissions par appareil, authentification et limites de ressources. Aucun port public ouvert automatiquement. Nelsius ID peut fournir une identité fédérée ultérieurement ; Nelsius Cloud peut héberger un worker isolé ; les fichiers et secrets ne sont jamais synchronisés par défaut. SDK et CLI utilisables hors écosystème.

## 13. Stack et arborescence GitHub proposée

Rust/Tokio, reqwest/Hyper, rustls, rusqlite derrière un port, tracing, Tauri 2, Svelte/TypeScript, WebExtensions, UniFFI, FFmpeg, GitHub Actions. Versions exactes à sélectionner et verrouiller lors du bootstrap ; vérifier compatibilité, licences et sécurité. HTTP/3, WASM et adaptateurs supplémentaires derrière des fonctionnalités optionnelles.

```text
universal-downloader/
  Cargo.toml
  Cargo.lock
  crates/
    domain/ contracts/ engine/ scheduler/ segment/
    network/ storage/ protocol-http/ security/ telemetry/
    media/ daemon/ browser-bridge/ remote-gateway/
  apps/
    cli/ desktop/ android/ extension/
  sdk/
    bindings/ schemas/
  config/
    defaults.toml
  tests/
    integration/ fixtures/ fault-injection/ compatibility/
  benchmarks/
    scenarios/ runners/ reports/
  docs/
    architecture/ adr/ api/ security/ roadmap/ handoff/
  .github/workflows/
  README.md
  CONTRIBUTING.md
  SECURITY.md
  CHANGELOG.md
```

Créer les crates au fur et à mesure, pas de modules vides artificiels. Dépôt initial unique, nom et licence à valider ; documenter les ADR, contrats, décisions, état réel des tests et prochaines tâches pour permettre la reprise par un humain ou une autre IA. Ne jamais versionner les secrets ni les fichiers téléchargés.

## 14. Tests et critères de validation

Tests unitaires des invariants, property-based tests de couverture des plages, intégration avec serveur HTTP contrôlé, tests de concurrence et annulation, injection de fautes (Toxiproxy/netem ou équivalent), crash/reprise, fuzzing des parseurs, tests sécurité et compatibilité OS/navigateurs. CI : formatage, Clippy, tests, audit dépendances, builds par plateforme et rapports. Tests de charge et benchmarks séparés des tests unitaires.

| Scénario | Critère de passage proposé |
|---|---|
| Plages, segmentation et redistribution | Couverture exacte, aucun chevauchement d'écriture, hash identique |
| Serveur sans Range / taille inconnue | Fallback séquentiel correct |
| ETag modifié / lien expiré | Aucun mélange de versions, reprise sûre ou demande utilisateur |
| Crash à chaque frontière de checkpoint | Aucun octet déclaré durable perdu ou corrompu dans les scénarios testés |
| Disque plein / permissions | Erreur explicite, état récupérable, aucun écrasement |
| 429/503 / pertes / latence | Backoff, respect des limites, reprise sans boucle infinie |
| API locale / secrets / chemins | Requêtes non autorisées rejetées, absence de secrets dans logs |
| Gros fichier / tâches multiples | Mémoire bornée, équité, annulation et UI réactives |

Benchmarks comparatifs IDM, aria2, FDM et navigateur natif : mêmes machines, serveurs, fichiers, conditions et profils ; répétitions, médiane et p95, publication des versions et scripts. Mesurer débit utile, temps total, CPU, RAM, RTT sous charge, erreurs, octets retéléchargés et temps de reprise. Scénarios : réseau stable, débit limité, forte latence, pertes, Wi-Fi fluctuant, concurrence avec navigation, serveur limité, gros fichiers. Cibles provisoires à valider après baseline : au moins 90 % du débit de référence sur réseau stable compatible, surcoût RTT p95 inférieur à 50 ms en mode équilibré dans un scénario contrôlé, mémoire moteur inférieure à 128 MiB pour quatre tâches HTTP sur machine de référence. Ces chiffres sont des objectifs expérimentaux, pas des résultats acquis ; arbitrer débit/latence et publier les écarts.

## 15. Roadmap et portes de validation

| Version | Livrables | Condition de sortie |
|---|---|---|
| V0.1 | Workspace, domaine, contrats, ADR, CI, serveur de test | Build et tests verts, documentation de reprise |
| V0.2 | HTTP séquentiel et Range, segmentation, stockage, reprise | Hash exact, fallback, crash tests |
| V0.3 | Contrôle réseau, scheduler, quotas, benchmarks | Mesures reproductibles et politiques stables |
| V0.4 | Daemon, CLI, API v1, IPC, secrets | Authentification, idempotence, reconnexion |
| V0.5 | Desktop Tauri, files, catégories, planification | Tests UX et cycle de vie indépendant |
| V0.6 | Extensions Chromium/Firefox et Chrono | Matrice de compatibilité et tests authentifiés |
| V0.7 | HLS/DASH VOD, FFmpeg, SDK plugins, adaptateurs supplémentaires | Intégrité média, isolation et licences |
| V0.8 | Android, appairage et contrôle distant | Tests de fond, sécurité distante, révocation |
| V0.9 | Audit, optimisation, packaging, compatibilité | Aucun défaut critique connu, benchmarks publiés |
| V1.0 | Distribution stable, mises à jour signées, documentation | Critères de publication satisfaits |

Les fonctionnalités FTP/FTPS, BitTorrent, HTTP/3, multi-source, live et iOS sont conditionnées par des études et tests dédiés ; elles ne bloquent pas nécessairement V1.0. Aucun calendrier de publication n'est engagé par ce document.

## 16. Première itération V0.1

- [ ] Valider nom du dépôt, visibilité et licence.
- [ ] Initialiser workspace, README, CONTRIBUTING, SECURITY et ADR-001 (architecture modulaire).
- [ ] Définir TaskId, SourceRef, SegmentRange, TaskState, DownloadError et invariants.
- [ ] Définir ports de stockage, protocole, événements, horloge et politique réseau.
- [ ] Construire serveur de test local : 200, 206, 416, ETag, interruptions, réponses malformées.
- [ ] Configurer CI et tests de domaine, fixtures et scénarios de reprise.
- [ ] Documenter commandes de build/test, état du projet et backlog V0.2.

## 17. Décisions ouvertes et risques

Nom commercial, licence, visibilité GitHub, versions de dépendances, plateforme de référence, modèle de distribution FFmpeg, architecture exacte de Chrono, limites mobiles, protocole distant et seuils de performance restent à confirmer. Le contrôle réseau ne garantit pas la suppression du bufferbloat ; les navigateurs ne donnent pas tous accès aux mêmes données ; les liens authentifiés ne sont pas toujours renouvelables. La modularité doit être équilibrée avec le coût des abstractions. Aucun dépôt, code, benchmark ou audit n'a été réalisé dans cette révision documentaire.

## 18. Journal des modifications

V2 : séparation des responsabilités, contrats internes et API, cycle de vie, segmentation sûre, contrôle adaptatif, durabilité après crash, modèle de menaces, intégrations facultatives, stratégie de tests, critères de validation et roadmap détaillée. La V1 demeure une référence historique ; la V2 devient la spécification proposée pour le développement.