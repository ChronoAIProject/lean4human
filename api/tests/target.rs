use super::*;
use ring::digest::{digest, SHA256};
use std::collections::BTreeMap;

pub(crate) const BOUND: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const BACKFILLED: &str = "4444444444444444444444444444444444444444";
pub(crate) const ADMITTED: &str = "ffffffffffffffffffffffffffffffffffffffff";
const SOURCE_SHA: &str = "2222222222222222222222222222222222222222";
const ADMISSION_PR_HEAD: &str = "1111111111111111111111111111111111111111";
const TEMPLATE: &str = "the-omega-institute/lean4human-prover-template";
const ID: &str = "example";
const REGISTRY: &str = "lean/targets.json";
const ANSWERS: [&str; 2] = [
    ".chrono-harness/template-answers.yml",
    "lean/engineering/.chrono-harness/template-answers.yml",
];
const TARGET: &str = "lean/targets/example/Target.lean";
const PROPOSAL: &str = "lean/preparation/example/proposal.json";
const INPUT_DIR: &str = "lean/preparation/portal-publication";
const INPUT_README: &str = "lean/preparation/portal-publication/README.md";
const INPUT_LEAN: &str = "lean/preparation/portal-publication/Target.lean";
const AUDIT: &str = "lean/preparation/example/audit.json";
const CHECKER: &str = "55048672a6a06975ea8b588e2d4e93f374581cda";
const WORKFLOW: &str = ".github/workflows/paper-proof.yml";
pub(crate) const PUBLISHER: &str = ".github/workflows/paper-publish.yml";
pub(crate) const STATEMENT: &str = "For every natural number n, n + 0 = n.";
pub(super) const LEAN: &str =
    "import Mathlib.Data.Nat.Basic\r\n\r\ndef wishpool_target_prop : Prop := ∀ n : Nat, n + 0 = n";

#[derive(Default)]
pub(crate) struct TargetMock {
    pub(super) repository: MockRepository,
    pub(crate) tokens: usize,
    pub(crate) mutations: usize,
    pub(crate) lose_response: bool,
    backfilled: bool,
    conflict: bool,
    nonempty_initial: bool,
    overwrite_branch: bool,
    published: bool,
    pub(crate) invalid_asset: bool,
    pub(crate) invalid_publisher: bool,
    pub(crate) unprotected: bool,
    permission_denied: bool,
    rebound: BTreeMap<String, Vec<u8>>,
    admitted: BTreeMap<String, Vec<u8>>,
}

impl TargetMock {
    pub(super) fn head(&self) -> &'static str {
        if !self.admitted.is_empty() || self.overwrite_branch {
            ADMITTED
        } else if self.backfilled {
            BACKFILLED
        } else if !self.rebound.is_empty() {
            BOUND
        } else {
            INITIAL_COMMIT
        }
    }

    pub(crate) fn publication(&self) -> (&str, &[u8]) {
        (
            std::str::from_utf8(&self.rebound[INPUT_README]).unwrap(),
            &self.rebound[INPUT_LEAN],
        )
    }

    pub(crate) fn admit(&mut self, lean: &str, statement: &str) {
        let name = self.repository.name;
        let repo = format!("lean4human/{name}");
        let mut registry = registry(&repo);
        let scope = json!({
            "source_sha256": hash(statement), "target_digest": hash(lean),
            "preparer":"test-proposal-operation", "reviewer":"test-audit-operation",
        });
        let source = json!({"revision":SOURCE_SHA,"path":"README.md","sha256":hash(statement)});
        let proposal = json!({
            "schema":"mathesis.paper-target-proposal.v1","repository":repo,"target_id":ID,
            "source":source,"source_digest":hash(statement),"kind":"open-question","environment":registry["environment"],
            "target":{"state":"preparing","lean":lean,"target_digest":hash(lean)},
            "producer_operation":"test-proposal-operation","review_scope":scope,
        });
        let canonical = format!("{}\n", serde_json::to_string_pretty(&proposal).unwrap());
        let audit = json!({
            "schema":"mathesis.paper-target-audit.v1","repository":repo,"target_id":ID,
            "source_digest":hash(statement),"proposal_digest":hash(&canonical),
            "reviewer_operation":"test-audit-operation","disposition":"supported","omitted_source_clauses":[],
        }).to_string();
        let mut review = scope;
        review["evidence"] = json!({
            "owner_pull_request":2,"proposal_sha256":hash(&canonical),"audit_sha256":hash(&audit),
        });
        registry["targets"][ID] = json!({
            "state":"ready","kind":"open-question","source":source,"target_digest":hash(lean),"review":review,
        });
        self.admitted.extend([
            (REGISTRY.into(), registry.to_string().into_bytes()),
            (TARGET.into(), lean.into()),
            (PROPOSAL.into(), canonical.into_bytes()),
            (AUDIT.into(), audit.into_bytes()),
            ("README.md".into(), statement.into()),
        ]);
    }

    pub(crate) fn publish_elaboration(&mut self) {
        self.published = true;
    }

    fn release_assets(&self) -> [Vec<u8>; 2] {
        let name = self.repository.name;
        let elaboration = json!({
            "schema":"mathesis.target-elaboration.v1", "closed_prop_guard":true,
            "environment":registry(TEMPLATE)["environment"],
            "environment_files":{
                "lake-manifest.json":hash("lake-manifest.json"),
                "lakefile.toml":hash("lakefile.toml"),
                "lean-toolchain":hash("lean-toolchain"),
            },
            "targets":{ID: hash(&self.admitted[TARGET])},
        })
        .to_string()
        .into_bytes();
        let admission = json!({
            "schema":"mathesis.paper-elaboration-evidence.v1","repository":format!("lean4human/{name}"),
            "revision":ADMITTED,"harness_revision":CHECKER,"elaboration_sha256":hash(&elaboration),
            "execution":{"run_id":501,"run_attempt":2,"workflow_id":17,"artifact_digest":format!("sha256:{}",hash("original artifact")),
                "run_url":format!("https://github.com/lean4human/{name}/actions/runs/501")},
        }).to_string().into_bytes();
        [admission, elaboration]
    }

    pub(super) fn respond(
        &mut self,
        method: &str,
        path: &str,
        query: Option<&str>,
        auth: &str,
        body: &[u8],
    ) -> Response {
        let MockRepository { name, id } = self.repository;
        let repo = format!("lean4human/{name}");
        if method == "POST" && path == "/graphql" {
            assert_eq!(auth, "Bearer mock-target-contents-token");
            let request: Value = serde_json::from_slice(body).unwrap();
            assert!(request["query"]
                .as_str()
                .unwrap()
                .contains("createCommitOnBranch"));
            let input = &request["variables"]["input"];
            assert_eq!(
                input["branch"],
                json!({"repositoryNameWithOwner":repo,"branchName":"main"})
            );
            assert_eq!(input["expectedHeadOid"], self.head());
            let additions = input["fileChanges"]["additions"].as_array().unwrap();
            let expected_paths = if self.head() == INITIAL_COMMIT {
                vec![REGISTRY, ANSWERS[0], ANSWERS[1], INPUT_README, INPUT_LEAN]
            } else {
                vec![INPUT_README, INPUT_LEAN]
            };
            assert_eq!(
                additions
                    .iter()
                    .map(|entry| entry["path"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                expected_paths
            );
            if self.head() == INITIAL_COMMIT {
                let expected_registry =
                    serde_json::to_string_pretty(&self::registry(&repo)).unwrap() + "\n";
                let expected_root = format!("repository: \"{repo}\"\ndev_branch: \"main\"\n");
                let expected_engineering = format!("dev_branch: main\nrepository: {repo}\n");
                for (entry, name, bytes) in [
                    (&additions[0], REGISTRY, expected_registry),
                    (&additions[1], ANSWERS[0], expected_root),
                    (&additions[2], ANSWERS[1], expected_engineering),
                ] {
                    assert_eq!(
                        entry,
                        &json!({"path":name,"contents":STANDARD.encode(&bytes)})
                    );
                }
            }
            self.mutations += 1;
            if self.conflict {
                self.overwrite_branch = true;
                return Json(json!({"errors":[{"message":"head changed"}]})).into_response();
            }
            if self.head() != INITIAL_COMMIT {
                self.backfilled = true;
            }
            for entry in additions {
                assert!(self
                    .rebound
                    .insert(
                        entry["path"].as_str().unwrap().into(),
                        STANDARD
                            .decode(entry["contents"].as_str().unwrap())
                            .unwrap(),
                    )
                    .is_none());
            }
            if self.lose_response {
                let lost = futures_util::stream::once(async {
                    Err::<String, _>(std::io::Error::other("mock target response interrupted"))
                });
                return (StatusCode::OK, Body::from_stream(lost)).into_response();
            }
            return Json(json!({"data":{"createCommitOnBranch":{"commit":{"oid":self.head()}}}}))
                .into_response();
        }
        assert_eq!(method, "GET");
        let path = path.strip_prefix(&format!("/repos/{repo}/")).unwrap();
        if let Some(file) = path.strip_prefix("contents/") {
            assert!(matches!(
                auth,
                "Bearer mock-installation-token" | "Bearer mock-target-read-token"
            ));
            let revision = query.unwrap().strip_prefix("ref=").unwrap();
            if (file == INPUT_DIR || file == "lean/preparation") && revision != INITIAL_COMMIT {
                let prefix = format!("{file}/");
                return if self
                    .rebound
                    .keys()
                    .chain(self.admitted.keys())
                    .any(|path| path.starts_with(&prefix))
                {
                    Json(json!([])).into_response()
                } else {
                    StatusCode::NOT_FOUND.into_response()
                };
            }
            let content = match (file, revision) {
                (REGISTRY, INITIAL_COMMIT) => {
                    let mut initial = registry(TEMPLATE);
                    if self.nonempty_initial {
                        initial["targets"][ID] = json!({"state":"preparing"});
                    }
                    Some(initial.to_string().into_bytes())
                }
                (REGISTRY, ADMITTED) if self.overwrite_branch => {
                    Some(registry("wrong/repo").to_string().into_bytes())
                }
                (_, INITIAL_COMMIT) if file == ANSWERS[0] => {
                    Some(format!("repository: \"{TEMPLATE}\"\ndev_branch: \"main\"\n").into_bytes())
                }
                (_, INITIAL_COMMIT) if file == ANSWERS[1] => {
                    Some(format!("dev_branch: main\nrepository: {TEMPLATE}\n").into_bytes())
                }
                ("lean/targets" | "lean/preparation" | "lean/proofs", INITIAL_COMMIT) => None,
                (WORKFLOW, ADMITTED) => {
                    Some(include_bytes!("fixtures/mathesis/paper-proof.yml").to_vec())
                }
                (PUBLISHER, ADMITTED) => {
                    Some(include_bytes!("fixtures/mathesis/paper-publish.yml").to_vec())
                }
                (_, ADMITTED) if file.starts_with("lean/environment/") => Some(
                    file.strip_prefix("lean/environment/")
                        .unwrap()
                        .as_bytes()
                        .to_vec(),
                ),
                (_, ADMITTED | ADMISSION_PR_HEAD | SOURCE_SHA) => self
                    .admitted
                    .get(file)
                    .or_else(|| self.rebound.get(file))
                    .cloned(),
                (_, BOUND | BACKFILLED) => self.rebound.get(file).cloned(),
                _ => panic!("unexpected Git file {file} at {revision}"),
            };
            return match content {
                Some(bytes) => Json(json!({"type":"file","path":file,"encoding":"base64","size":bytes.len(),"content":STANDARD.encode(bytes)})).into_response(),
                None => StatusCode::NOT_FOUND.into_response(),
            };
        }
        if let Some(range) = path.strip_prefix("compare/") {
            assert!(matches!(
                auth,
                "Bearer mock-installation-token" | "Bearer mock-target-read-token"
            ));
            let (from, to) = range.split_once("...").unwrap();
            assert!(matches!(
                from,
                INITIAL_COMMIT | SOURCE_SHA | BOUND | BACKFILLED
            ));
            assert_eq!(to, self.head());
            return Json(json!({"merge_base_commit":{"sha":from}})).into_response();
        }
        let bot = json!({"id":41898282,"login":"github-actions[bot]","type":"Bot"});
        let result = match path {
            "branches/main" => json!({"protected":!self.unprotected,"commit":{"sha":ADMITTED}}),
            "actions/runs/502/attempts/1" => {
                assert!(auth.is_empty());
                json!({
                    "id":502, "run_attempt":1, "workflow_id":18, "repository":{"id":id},
                    "head_repository":{"id":id}, "head_sha":ADMITTED, "head_branch":"main",
                    "path":PUBLISHER, "event":"workflow_run", "status":"completed", "conclusion":"success",
                })
            }
            "actions/runs/502/attempts/1/jobs" => json!({"jobs":[{
                "name":"preserve","conclusion":"success","steps":[{
                    "name":"Preserve the original receipt with exact execution provenance",
                    "conclusion":if self.invalid_publisher {"skipped"} else {"success"},
                }],
            }]}),
            "collaborators/example-owner/permission" => {
                assert!(matches!(
                    auth,
                    "Bearer mock-installation-token" | "Bearer mock-target-read-token"
                ));
                json!({"permission":if self.permission_denied {"write"} else {"admin"},"user":{"id":77,"login":"example-owner"}})
            }
            "pulls/2" => json!({
                "number":2,"merged":true,"merge_commit_sha":ADMITTED,"head":{"sha":ADMISSION_PR_HEAD},
                "base":{"ref":"main","repo":{"id":id,"full_name":repo}},
                "merged_by":{"login":"example-owner","id":77,"type":"User"},
            }),
            "pulls/2/files" => json!([REGISTRY, TARGET, PROPOSAL, AUDIT]
                .map(|path| json!({"filename":path,"status":"added"}))),
            path if path.starts_with("releases/tags/") => {
                assert_eq!(path, format!("releases/tags/paper-elaboration-{ADMITTED}"));
                if !self.published {
                    return StatusCode::NOT_FOUND.into_response();
                }
                let assets = self.release_assets();
                json!({
                    "tag_name":format!("paper-elaboration-{ADMITTED}"),"draft":false,"target_commitish":ADMITTED,"author":bot,
                    "assets":(["admission.json","elaboration.json"].iter().zip(assets.iter()).enumerate().map(|(index,(name, bytes))| json!({
                        "id":index+1,"name":name,"size":bytes.len(),"digest":format!("sha256:{}",hash(bytes)),"uploader":bot,
                    })).collect::<Vec<_>>()),
                })
            }
            "releases/assets/1" => return self.release_assets()[0].clone().into_response(),
            "releases/assets/2" => {
                let mut bytes = self.release_assets()[1].clone();
                if self.invalid_asset {
                    bytes[0] = b'?';
                }
                return bytes.into_response();
            }
            "actions/runs/501/attempts/2" => json!({
                "id":501,"run_attempt":2,"workflow_id":17,"repository":{"id":id},"head_repository":{"id":id},
                "head_sha":ADMITTED,"head_branch":"main","html_url":format!("https://github.com/{repo}/actions/runs/501"),
                "path":WORKFLOW,"event":"push","status":"completed","conclusion":"success",
            }),
            "actions/runs/501/attempts/2/jobs" => json!({"jobs":[{
                "name":"Paper contribution checks","conclusion":"success",
                "steps":[
                    {"name":"Extract target statements for maintenance validation","conclusion":"success"},
                    {"name":"Preserve actual inputs and receipts","conclusion":"success"},
                ],
            }]}),
            "actions/runs/501/artifacts" => json!({"artifacts":[{
                "name":"paper-proof-catalog-2","digest":format!("sha256:{}",hash("original artifact")),
                "workflow_run":{"id":501,"head_sha":ADMITTED,"repository_id":id},
            }]}),
            _ => panic!("unexpected GitHub target request {path}"),
        };
        Json(result).into_response()
    }
}

fn registry(repo: &str) -> Value {
    json!({
        "schema":"mathesis.paper-targets.v1","repository":repo,"branch":"main","auto_merge":false,
        "harness_revision":CHECKER,"targets":{},
        "environment":{"lean_toolchain":"leanprover/lean4:v4.35.0","mathlib_revision":"56a005855ea17e0b0958f73ec801ae140b0a1679"},
    })
}

fn hash(bytes: impl AsRef<[u8]>) -> String {
    digest(&SHA256, bytes.as_ref())
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn lost_atomic_commit_response_recovers_frozen_publication_with_no_second_token() {
    let fixture = Fixture::new(Mock {
        target: TargetMock {
            lose_response: true,
            ..TargetMock::default()
        },
        ..Mock::default()
    })
    .await;
    let status = fixture.service().resume(fixture.id).await.unwrap();
    assert_eq!(
        failure(&status),
        FailureCode::TargetInitializationUnconfirmed
    );
    assert_eq!(fixture.saved().await.get_str("stage").unwrap(), "failed");
    fixture.service().resume(fixture.id).await.unwrap();
    fixture.assert_waiting_target().await;
    let mock = fixture.mock.lock().await;
    assert_eq!(mock.target.tokens, 1);
    assert_eq!(mock.target.mutations, 1);
    assert_eq!(mock.target.publication().1, LEAN.as_bytes());
    assert_eq!(mock.hook_create_calls, 1);
    drop(mock);
    fixture.finish(1).await;
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn legacy_awaiting_target_backfills_only_the_preparation_files() {
    let fixture = Fixture::new(Mock::default()).await;
    fixture.service().resume(fixture.id).await.unwrap();
    // Simulate the identity-only commit and database row produced by the old initializer.
    {
        let mut mock = fixture.mock.lock().await;
        mock.target.rebound.remove(INPUT_README);
        mock.target.rebound.remove(INPUT_LEAN);
        mock.target
            .rebound
            .insert(PROPOSAL.into(), b"maintainer work".to_vec());
        mock.target
            .rebound
            .insert(INPUT_LEAN.into(), b"other Lean bytes".to_vec());
    }
    fixture
        .collection
        .update_one(
            doc! {"_id": fixture.id},
            doc! {
                "$unset": {"repository.publicationCommitSha": ""},
                "$set": {"title": "Display title changed"},
            },
        )
        .await
        .unwrap();
    let status = fixture.service().resume(fixture.id).await.unwrap();
    assert_eq!(failure(&status), FailureCode::TargetReadUnavailable);
    {
        let mut mock = fixture.mock.lock().await;
        assert_eq!(mock.target.mutations, 1);
        assert_eq!(
            mock.target.rebound.remove(INPUT_LEAN).unwrap(),
            b"other Lean bytes"
        );
        mock.target.lose_response = true;
    }
    let status = fixture.service().resume(fixture.id).await.unwrap();
    assert_eq!(
        failure(&status),
        FailureCode::TargetInitializationUnconfirmed
    );
    fixture.service().resume(fixture.id).await.unwrap();
    fixture.service().resume(fixture.id).await.unwrap();
    let saved = fixture.saved().await;
    assert_eq!(saved.get_str("stage").unwrap(), "provisioning");
    assert_eq!(
        saved
            .get_document("repository")
            .unwrap()
            .get_str("publicationCommitSha")
            .unwrap(),
        BACKFILLED
    );
    let mock = fixture.mock.lock().await;
    let (readme, lean) = mock.target.publication();
    assert!(readme.contains("    Add zero\n"));
    assert!(!readme.contains("Display title changed"));
    assert_eq!(lean, LEAN.as_bytes());
    assert_eq!(mock.target.rebound[PROPOSAL], b"maintainer work");
    assert_eq!(mock.target.tokens, 2);
    assert_eq!(mock.target.mutations, 2);
    drop(mock);
    fixture.finish(1).await;
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn unsafe_template_and_competing_branch_write_never_overwrite_remote_files() {
    let fixture = Fixture::new(Mock {
        target: TargetMock {
            nonempty_initial: true,
            ..TargetMock::default()
        },
        ..Mock::default()
    })
    .await;
    let status = fixture.service().resume(fixture.id).await.unwrap();
    assert_eq!(failure(&status), FailureCode::TargetWorkspaceConflict);
    {
        let mut mock = fixture.mock.lock().await;
        assert_eq!(mock.target.tokens, 0);
        mock.target.nonempty_initial = false;
        mock.target.conflict = true;
    }
    let status = fixture.service().resume(fixture.id).await.unwrap();
    assert_eq!(
        failure(&status),
        FailureCode::TargetInitializationUnconfirmed
    );
    let status = fixture.service().resume(fixture.id).await.unwrap();
    assert_eq!(failure(&status), FailureCode::TargetWorkspaceConflict);
    let mock = fixture.mock.lock().await;
    assert_eq!(mock.target.tokens, 1);
    assert_eq!(mock.target.mutations, 1);
    assert!(mock.target.rebound.is_empty());
    drop(mock);
    fixture.finish(1).await;
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn readback_requires_matching_target_and_authenticated_admission() {
    let fixture = Fixture::new(Mock::default()).await;
    fixture.service().resume(fixture.id).await.unwrap();
    fixture
        .mock
        .lock()
        .await
        .target
        .admit("def wishpool_target_prop : Prop := True\n", STATEMENT);
    let status = fixture.service().resume(fixture.id).await.unwrap();
    assert_eq!(failure(&status), FailureCode::TargetPropositionMismatch);
    fixture.mock.lock().await.target.admit(LEAN, STATEMENT);
    fixture.service().resume(fixture.id).await.unwrap();
    fixture.assert_waiting_target().await;
    {
        let mut mock = fixture.mock.lock().await;
        mock.target.publish_elaboration();
        mock.target.invalid_asset = true;
    }
    let status = fixture.service().resume(fixture.id).await.unwrap();
    assert_eq!(failure(&status), FailureCode::TargetAdmissionConflict);
    {
        let mut mock = fixture.mock.lock().await;
        mock.target.invalid_asset = false;
        mock.target.permission_denied = true;
    }
    let status = fixture.service().resume(fixture.id).await.unwrap();
    assert_eq!(failure(&status), FailureCode::TargetAdmissionConflict);
    assert!(!fixture.saved().await.contains_key("target"));
    fixture.mock.lock().await.target.permission_denied = false;
    fixture.service().resume(fixture.id).await.unwrap();
    let saved = fixture.saved().await;
    assert_eq!(saved.get_str("stage").unwrap(), "ready");
    let target = saved.get_document("target").unwrap();
    assert_eq!(target.get_str("baselineSha").unwrap(), ADMITTED);
    assert_eq!(target.get_str("digest").unwrap(), hash(LEAN));
    assert_eq!(target.get_str("id").unwrap(), ID);
    assert_eq!(target.get_str("contributionUrl").unwrap(), format!(
        "https://github.com/lean4human/{NAME}/new/main?filename=lean%2Fproofs%2Fexample%2FSolution.lean"
    ));
    assert_eq!(fixture.mock.lock().await.target.mutations, 1);
    fixture.finish(1).await;
}
