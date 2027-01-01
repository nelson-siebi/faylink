import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from native_notices import notice_summary


class NoticesTest(unittest.TestCase):
    def test_only_counts_and_known_kinds(self):
        result = notice_summary([{"kind": "Completed", "task": "secret"},
                                 {"kind": "Completed"}, {"kind": "Failed"},
                                 {"kind": "https://secret.example"}], 1)
        self.assertIn("2 téléchargement(s) terminé(s)", result)
        self.assertIn("1 téléchargement(s) en échec", result)
        self.assertNotIn("secret", result)
        self.assertEqual(notice_summary([{"kind": "Paused"}]), "")
