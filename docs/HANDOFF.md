# Reprise du projet

1. Lire AGENTS.md puis ARCHITECTURE_V2.md, DECISIONS.md, ROADMAP.md et PROJECT_STATUS.md.
2. Inspecter la branche main, les commits et les fichiers réels. La V1 Gemini est une archive, non normative.
3. La V0.2 comprend transport HTTP, stockage et nouveau runtime local indépendant (ADR-003, ADR-004, ADR-005). Les tests HTTP vers disque, y compris reprise entre deux processus CLI, ont réussi sous Linux et Windows (CI 53020373182); vérifier le résultat macOS encore en attente lors de la publication.
4. Prochaine tâche: vérifier la CI macOS du runtime et corriger les éventuelles erreurs; puis ajouter retries/backoff, scheduler global, événements de progression, erreurs disque, reprise de finalisation et tests HTTPS. Les écritures et SQLite utilisent spawn_blocking. Le runtime conserve les checkpoints après publication; ne pas prétendre avoir un nettoyage ou un état Completed atomique. Respecter les préconditions de durabilité et les limites des leases. Ne pas anticiper les interfaces graphiques.
5. Mettre à jour l'état du projet et les décisions après chaque lot, en distinguant prévu, implémenté et testé.
6. Nom Faylink provisoire; fichier LICENSE Apache-2.0 existant, préservé. Aucun compte Nelsius obligatoire.

Lot suivant (ADR-006): retries, batch scheduler, adaptation et checkpoints regroupés. Vérifier la CI du commit exact avant promotion, y compris benchmark Linux. La comparaison IDM nécessite un environnement autorisé avec le logiciel installé; ne pas inventer de résultats.
