# Reprise du projet

1. Lire AGENTS.md puis ARCHITECTURE_V2.md, DECISIONS.md, ROADMAP.md et PROJECT_STATUS.md.
2. Inspecter la branche main, les commits et les fichiers réels. La V1 Gemini est une archive, non normative.
3. La V0.2 comprend le transport HTTP et le stockage durable indépendants (ADR-003 et ADR-004). Le coordinateur reste en mémoire; aucun téléchargement complet HTTP vers disque ni benchmark n'est validé.
4. Prochaine tâche: vérifier la CI du dernier commit (macOS a été annulé sur les deux lots précédents), corriger les éventuels problèmes, puis composer transport, planificateur et stockage dans un runtime minimal et CLI. Prévoir un pool bloquant pour SQLite et fichiers, lier epoch et lease, synchroniser puis enregistrer les plages avant de libérer une lease; couvrir les reprises et le fallback séquentiel. Respecter les préconditions de durabilité et les limites des leases. Ne pas anticiper les interfaces graphiques.
5. Mettre à jour l'état du projet et les décisions après chaque lot, en distinguant prévu, implémenté et testé.
6. Nom Faylink provisoire; fichier LICENSE Apache-2.0 existant, préservé. Aucun compte Nelsius obligatoire.
