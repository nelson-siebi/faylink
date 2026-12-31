# Reprise du projet

1. Lire AGENTS.md puis ARCHITECTURE_V2.md, DECISIONS.md, ROADMAP.md et PROJECT_STATUS.md.
2. Inspecter la branche main, les commits et les fichiers réels. La V1 Gemini est une archive, non normative.
3. Le premier lot V0.2 implémente et teste le transport HTTP sur le serveur local (voir PROJECT_STATUS.md et ADR-003). Le coordinateur reste en mémoire; aucun téléchargement complet sur disque ni benchmark n'est validé.
4. Prochaine tâche: vérifier la CI du dernier commit, puis implémenter le stockage durable, intégrer le transport HTTP déjà testé et composer un CLI minimal. Respecter les préconditions de durabilité et les limites des leases. Ne pas anticiper les interfaces graphiques.
5. Mettre à jour l'état du projet et les décisions après chaque lot, en distinguant prévu, implémenté et testé.
6. Nom Faylink provisoire; fichier LICENSE Apache-2.0 existant, préservé. Aucun compte Nelsius obligatoire.
