# Reprise du projet

1. Lire AGENTS.md puis ARCHITECTURE_V2.md, DECISIONS.md, ROADMAP.md et PROJECT_STATUS.md.
2. Inspecter la branche main, les commits et les fichiers réels. La V1 Gemini est une archive, non normative.
3. La V0.2 comprend transport HTTP, stockage et nouveau runtime local indépendant (ADR-003, ADR-004, ADR-005). Les tests HTTP vers disque, y compris reprise entre deux processus CLI, ont réussi sous Linux et Windows (CI 53020373182); vérifier le résultat macOS encore en attente lors de la publication.
4. Prochaine tâche: vérifier la CI macOS du runtime et corriger les éventuelles erreurs; puis ajouter retries/backoff, scheduler global, événements de progression, erreurs disque, reprise de finalisation et tests HTTPS. Les écritures et SQLite utilisent spawn_blocking. Le runtime conserve les checkpoints après publication; ne pas prétendre avoir un nettoyage ou un état Completed atomique. Respecter les préconditions de durabilité et les limites des leases. Ne pas anticiper les interfaces graphiques.
5. Mettre à jour l'état du projet et les décisions après chaque lot, en distinguant prévu, implémenté et testé.
6. Nom Faylink provisoire; fichier LICENSE Apache-2.0 existant, préservé. Aucun compte Nelsius obligatoire.

Lot ADR-006: retries, batch scheduler, adaptation et checkpoints regroupés, testés sur Linux (68 tests Rust) et Windows (67). CI 53022445529; vérifier le test macOS encore en cours lors de la publication. Le benchmark Linux release a réellement mesuré Faylink, Python et aria2; résultats bruts dans benchmarks/results/ et analyse dans benchmarks/README.md. La comparaison IDM nécessite un environnement autorisé avec le logiciel installé; ne pas inventer de résultats.

2027-01-01: ADR-007 ajoute le plafond partagé, priorités et journal SQLite de lots. Vérifier la CI exacte et le stress 2 Gio. Le manifeste doit être conservé; aucun daemon ou IPC opérationnel.
