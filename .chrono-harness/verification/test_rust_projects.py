import unittest

from rust_projects import missing_proofs


class RustProjectsTest(unittest.TestCase):
    def setUp(self):
        self.project = {
            "id": "api", "kind": "production", "language": "rust", "test_project": "api-tests",
            "actions": {"verify": {"operation": "prove.api", "tool": "verus"}},
        }
        self.file = {
            "owner": "api", "surface": "product", "path": "api/src/page.rs",
            "edges": [{"kind": "test-execution", "to": "test:api-tests"}],
            "verification": {"role": "program", "roots": [{"operation": "prove.api", "path": "api/src/page.rs"}]},
        }
        self.projects = {"projects": [self.project], "scripts": []}
        self.files = {"files": [self.file], "execution_plans": {"test:api-tests": {"operations": ["prove.api"]}}}

    def missing(self):
        return list(missing_proofs(self.projects, self.files))

    def test_product_source_selects_its_own_proof(self):
        self.assertEqual(self.missing(), [])
        self.file["owner"] = "shared"
        self.file["edges"].append({"kind": "runtime-input", "to": "project:api"})
        self.assertEqual(self.missing(), [])

    def test_foreign_source_or_another_projects_proof_is_insufficient(self):
        self.file["owner"] = "template"
        self.assertEqual(self.missing(), ["api"])
        self.file["owner"] = "api"
        self.projects["projects"].append(dict(self.project, id="other"))
        self.assertEqual(self.missing(), ["other"])

    def test_missing_unscheduled_and_unreachable_proof(self):
        self.files["execution_plans"]["test:api-tests"]["operations"].clear()
        self.assertEqual(self.missing(), ["api"])
        self.files["execution_plans"]["test:api-tests"]["operations"].append("prove.api")
        self.file["edges"].clear()
        self.assertEqual(self.missing(), ["api"])
        self.files["files"].clear()
        self.assertEqual(self.missing(), ["api"])

    def test_rust_tests_and_non_rust_projects(self):
        self.project["kind"] = "test"
        self.project["actions"].clear()
        self.assertEqual(self.missing(), [])
        self.project.update(kind="production", language="typescript")
        self.assertEqual(self.missing(), [])

    def test_script_uses_its_registered_test(self):
        self.projects["projects"] = []
        self.projects["scripts"] = [dict(self.project, path=self.file["path"], test_script="api-tests")]
        self.assertEqual(self.missing(), [])
        self.file["verification"]["role"] = "data"
        self.assertEqual(self.missing(), ["api"])


if __name__ == "__main__":
    unittest.main()
