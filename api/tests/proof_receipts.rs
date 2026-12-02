use super::*;
use axum::{
    body::{to_bytes, Body},
    http::Request,
};
use mongodb::bson::oid::ObjectId;
use std::{
    io::Write,
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering},
        Arc,
    },
};
use tower::ServiceExt;

const MOCK: &str = include_str!("fixtures/proof-receipt-provider.json");
const SLUG: &str = "the-omega-institute/lean4human-prover-example-a008365";
const REPOSITORY: u64 = 1479996813;
const RUN: u64 = 46772912669;
const WORKFLOW: u64 = 437662047;
const BASE: &str = "075a0befad859168dcd795fdf7769f2f05bdd6c3";
const HEAD: &str = "e8dfe6f879e5d286109d14677ed9c1c301467740";
const TARGET: &str = "detlefs-a008365";
const DIGEST: &str = "c40c9b0d14e28bd1e6bbf8c5876b3b0c8f408bed7b4be0438f966a1a72c89c4e";

fn registration() -> Registration {
    Registration {
        identity: ProblemIdentity::LegacyNumber(1),
        installation_id: "20".into(),
        repository_id: REPOSITORY.to_string(),
        target_id: TARGET.into(),
        target_digest: DIGEST.into(),
        baseline_sha: BASE.into(),
    }
}

fn attempt(registration: &Registration) -> Attempt<'_> {
    Attempt {
        registration,
        slug: SLUG,
        repository: REPOSITORY,
        run: RUN,
        attempt: 1,
    }
}

fn fork_fixture() -> Value {
    let mut fixture: Value = serde_json::from_str(MOCK).unwrap();
    let overrides = fixture["fork"]["attempt"].as_object().unwrap().clone();
    fixture["attempt"]
        .as_object_mut()
        .unwrap()
        .extend(overrides);
    fixture["artifact"]["workflow_run"]["head_repository_id"] =
        fixture["attempt"]["head_repository"]["id"].clone();
    fixture
}

fn original_identity() -> Value {
    json!({
        "repository": SLUG, "pull_request": 4, "contributor": "fixture-author",
        "contributor_id": 234, "base": BASE, "head": HEAD, "harness_revision": CHECKER
    })
}

fn archive(fixture: &Value, verdict: &str, log: &[u8]) -> Vec<u8> {
    archive_with_identity(fixture, verdict, log, original_identity())
}

fn archive_with_identity(fixture: &Value, verdict: &str, log: &[u8], identity: Value) -> Vec<u8> {
    let target = &fixture["registry"]["targets"][TARGET];
    let plan = json!({
        "schema": SCHEMA, "identity": identity, "branch": "main", "maintenance": false,
        "shards": [{
            "id": TARGET, "target": target, "environment": fixture["registry"]["environment"],
            "input_digest": DIGEST, "environment_files": {"lean-toolchain": DIGEST},
            "verification": {"target_digest": DIGEST, "toolchain": "fixture-toolchain"}
        }]
    });
    let receipt = json!({
        "schema": SCHEMA, "identity": identity, "target": TARGET, "kind": "open-question",
        "source": target["source"], "input_digest": DIGEST,
        "receipt": {"verdict": verdict, "target_digest": DIGEST, "solution_digest": DIGEST, "toolchain": "fixture-toolchain"},
        "comparison": {
            "backend": "lean-lake-comparator.v1", "sandboxed": true, "lean_kernel": true, "nanoda": true,
            "target_digest": DIGEST, "solution_digest": DIGEST, "toolchain": "fixture-toolchain",
            "report_digest": hash(b"original kernel result")
        }
    });
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in [
        ("plan.json", serde_json::to_vec(&plan).unwrap()),
        (
            "proof-output/receipt.json",
            serde_json::to_vec(&receipt).unwrap(),
        ),
        ("proof-output/kernel.log", log.to_vec()),
    ] {
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file(name, opts).unwrap();
        writer.write_all(&bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn exact_source_and_pinned_receipt_are_required() {
    let fixture: Value = serde_json::from_str(MOCK).unwrap();
    let registration = registration();
    let attempt = attempt(&registration);
    let run: Run = serde_json::from_value(fixture["attempt"].clone()).unwrap();
    let source = &fixture["source"]["data"]["node"];
    assert!(attempt
        .check_source(&run, &serde_json::from_value(source.clone()).unwrap())
        .is_ok());
    for (field, value) in [
        ("/workflowRun/runAttempt", json!(2)),
        ("/workflowRun/file/repositoryName", json!(SLUG)),
        (
            "/workflowRun/file/repositoryFileUrl",
            json!(format!("https://github.com/{SOURCE}/blob/main/{PATH}")),
        ),
        ("/app/databaseId", json!(7)),
    ] {
        let mut changed = source.clone();
        *changed.pointer_mut(field).unwrap() = value;
        assert!(attempt
            .check_source(&run, &serde_json::from_value(changed).unwrap())
            .is_err());
    }
    for (repository, expected) in [
        (ORGANIZATION_SOURCE, true),
        ("visitor/copied-policy", false),
    ] {
        let candidate = serde_json::to_string(source)
            .unwrap()
            .replace(SOURCE, repository);
        let suite = serde_json::from_str(&candidate).unwrap();
        assert_eq!(attempt.check_source(&run, &suite).is_ok(), expected);
    }
    let pull = attempt.check_pull(&run).unwrap();
    let registry = || serde_json::from_value(fixture["registry"].clone()).unwrap();
    for verdict in ["proved", "disproved"] {
        let archive = archive(&fixture, verdict, b"original kernel result");
        assert_eq!(
            check_archive(&attempt, &run, pull, registry(), &archive)
                .unwrap()
                .1
                .as_str(),
            verdict
        );
    }
    let wrong_log = archive(&fixture, "proved", b"wrong kernel result");
    assert_eq!(
        check_archive(&attempt, &run, pull, registry(), &wrong_log).err(),
        Some("receipt_evidence_mismatch")
    );
    let mut wrong_environment = fixture.clone();
    wrong_environment["registry"]["environment"]["lean_toolchain"] = json!("other");
    let wrong_environment = archive(&wrong_environment, "proved", b"original kernel result");
    assert_eq!(
        check_archive(&attempt, &run, pull, registry(), &wrong_environment).err(),
        Some("target_binding_mismatch")
    );
}

#[test]
fn rejects_conflicting_pull_associations_and_wrong_original_commits() {
    let fixture: Value = serde_json::from_str(MOCK).unwrap();
    let registration = registration();
    let attempt = attempt(&registration);
    let associated = fixture["attempt"]["pull_requests"][0].clone();
    let mut run = fixture["attempt"].clone();
    run["pull_requests"] = json!([associated, associated]);
    let parsed = serde_json::from_value(run.clone()).unwrap();
    assert_eq!(
        attempt.check_pull(&parsed).err(),
        Some("original_pull_request_unavailable")
    );
    run["pull_requests"] = json!([associated]);
    run["pull_requests"][0]["head"]["sha"] = json!(BASE);
    let parsed = serde_json::from_value(run).unwrap();
    assert_eq!(
        attempt.check_pull(&parsed).err(),
        Some("original_pull_request_mismatch")
    );

    for fixture in [fixture, fork_fixture()] {
        let run = serde_json::from_value(fixture["attempt"].clone()).unwrap();
        let pull = attempt.check_pull(&run).unwrap();
        for (field, invalid) in [
            ("base", json!(HEAD)),
            ("head", json!(BASE)),
            ("pull_request", json!(0)),
        ] {
            let mut identity = original_identity();
            identity[field] = invalid;
            let registry = serde_json::from_value(fixture["registry"].clone()).unwrap();
            let bytes =
                archive_with_identity(&fixture, "proved", b"original kernel result", identity);
            assert_eq!(
                check_archive(&attempt, &run, pull, registry, &bytes).err(),
                Some("receipt_identity_mismatch"),
                "{field}"
            );
        }
    }
}

#[test]
fn fork_attempt_accepts_an_empty_pull_request_association() {
    let fixture = fork_fixture();
    let run: Run = serde_json::from_value(fixture["attempt"].clone()).unwrap();
    let registration = registration();
    let attempt = attempt(&registration);
    assert_ne!(run.head_repository.id, REPOSITORY);
    assert!(attempt.check_pull(&run).unwrap().is_none());
    let original = serde_json::from_value(original_identity()).unwrap();
    let pull = &fixture["fork"]["pull"];
    let canonical: CanonicalPull = serde_json::from_value(pull.clone()).unwrap();
    assert_ne!(canonical.pull.base.sha, BASE);
    assert_ne!(canonical.pull.head.sha, HEAD);
    assert!(attempt
        .check_canonical_pull(&run, &original, &canonical)
        .is_ok());

    for (field, invalid) in [
        ("/id", json!(0)),
        ("/number", json!(5)),
        ("/base/repo/id", json!(1480000234)),
        ("/base/ref", json!("other")),
        ("/head/repo/id", json!(REPOSITORY)),
        ("/head/ref", json!("other")),
        ("/user/id", json!(235)),
    ] {
        let mut changed = pull.clone();
        *changed.pointer_mut(field).unwrap() = invalid;
        let canonical = serde_json::from_value(changed).unwrap();
        assert_eq!(
            attempt.check_canonical_pull(&run, &original, &canonical),
            Err("canonical_pull_request_mismatch"),
            "{field}"
        );
    }
}

#[test]
fn selects_the_attempt_artifact_before_checking_its_name() {
    let fixture = fork_fixture();
    let run = serde_json::from_value(fixture["attempt"].clone()).unwrap();
    let registration = registration();
    let fallback = attempt(&registration);
    let mut candidate = fixture["artifact"].clone();
    candidate["size_in_bytes"] = json!(1000);
    candidate["digest"] = json!(format!("sha256:{DIGEST}"));
    let mut decoy = candidate.clone();
    decoy["id"] = json!(123457);
    let upload = UploadWindow {
        started: stamp(Some("2026-12-01T23:47:11Z")).unwrap(),
        completed: stamp(Some("2026-12-01T23:47:13Z")).unwrap(),
    };
    let artifacts = |items: Vec<Value>| -> Artifacts {
        serde_json::from_value(json!({"total_count": items.len(), "artifacts": items})).unwrap()
    };

    decoy["name"] = json!("other");
    let ambiguous = artifacts(vec![candidate.clone(), decoy.clone()]);
    assert_eq!(
        ambiguous.original(&fallback, &run, &upload).err(),
        Some("artifact_binding_mismatch")
    );

    decoy["name"] = candidate["name"].clone();
    decoy["workflow_run"]["head_repository_id"] = json!(REPOSITORY);
    let duplicate_name = artifacts(vec![candidate.clone(), decoy]);
    let original = duplicate_name.original(&fallback, &run, &upload).unwrap();
    assert_eq!(original.id, 123456);
    assert_eq!(
        duplicate_name.check_name(original, 4, 1),
        Err("artifact_binding_mismatch")
    );

    candidate["name"] = json!("mathesis-proof-decision-5-1");
    let wrong_name = artifacts(vec![candidate]);
    let original = wrong_name.original(&fallback, &run, &upload).unwrap();
    assert_eq!(
        wrong_name.check_name(original, 4, 1),
        Err("artifact_binding_mismatch")
    );
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn signed_webhook_retries_and_publishes_only_the_verified_evidence() {
    receipt_delivery(false, "proved").await;
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn delayed_first_success_requires_its_own_captured_source_after_second_attempt_fails() {
    receipt_delivery(true, "proved").await;
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn verified_disproof_is_public_after_a_failed_rerun_and_legacy_inbox_replay() {
    receipt_delivery(true, "disproved").await;
}

async fn receipt_delivery(delayed: bool, verdict: &str) {
    let mut settings = crate::provisioning::tests::settings();
    settings.insert("GITHUB_WEBHOOK_SECRET".into(), "test-proof-app-hook".into());
    settings.insert("MONGODB_URI".into(), env::var("TEST_MONGODB_URI").unwrap());
    settings.insert(
        "MONGODB_DATABASE".into(),
        format!("proof_receipt_test_{}", ObjectId::new()),
    );
    let mut app = Application::new(
        json!({"name":"Lean4Human", "layout":"focus", "theme":"nyx"}),
        &settings,
    )
    .await
    .unwrap();
    let fixture = fork_fixture();
    let archive = archive(&fixture, verdict, b"original kernel result");
    let mut metadata = fixture["artifact"].clone();
    metadata["size_in_bytes"] = json!(archive.len());
    metadata["digest"] = json!(format!("sha256:{}", hash(&archive)));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}/", listener.local_addr().unwrap());
    Arc::get_mut(&mut app)
        .unwrap()
        .problem_provisioner
        .set_test_origin(origin.parse().unwrap());
    let (stop, shutdown) = tokio::sync::oneshot::channel();
    let blob = format!("{origin}blob");
    let available = Arc::new(AtomicBool::new(false));
    let canonical_author_available = Arc::new(AtomicBool::new(false));
    let current_attempt = Arc::new(AtomicI64::new(1));
    let delay_token = Arc::new(AtomicBool::new(false));
    let token_requested = Arc::new(tokio::sync::Notify::new());
    let release_token = Arc::new(tokio::sync::Notify::new());
    let routes = Router::new()
        .route("/app/installations/20/access_tokens", post({
            let delay = delay_token.clone();
            let requested = token_requested.clone();
            let release = release_token.clone();
            move |Json(body): Json<Value>| {
                let gate = delay.swap(false, Ordering::AcqRel).then(|| (requested.clone(), release.clone()));
                async move {
                    assert_eq!(body, json!({
                        "repository_ids": [REPOSITORY],
                        "permissions": {"actions": "read", "checks": "read", "contents": "read"}
                    }));
                    if let Some((requested, release)) = gate {
                        requested.notify_one();
                        release.notified().await;
                    }
                    (StatusCode::CREATED, Json(json!({"token": "mock-read-token"})))
                }
            }
        }))
        .route("/graphql", post({
            let response = fixture["source"].clone();
            let available = available.clone();
            let current_attempt = current_attempt.clone();
            move |headers: HeaderMap, Json(body): Json<Value>| {
                assert_eq!(body["variables"]["suite"], "CS_kwDOWDb1jc8AAAAdc_cekQ");
                assert_eq!(headers["authorization"], "Bearer mock-read-token");
                let mut response = response.clone();
                let attempt = current_attempt.load(Ordering::Acquire);
                response["data"]["node"]["workflowRun"]["runAttempt"] = json!(attempt);
                if !available.load(Ordering::Acquire) {
                    response["data"]["node"]["workflowRun"]["file"] = Value::Null;
                } else if attempt == 2 {
                    response["data"]["node"]["workflowRun"]["file"]["repositoryFileUrl"] =
                        json!(format!("https://github.com/{SOURCE}/blob/main/{PATH}"));
                }
                async { Json(response) }
            }
        }))
        .route(&format!("/repos/{SLUG}/actions/runs/{RUN}/attempts/1"), get({
            let response = fixture["attempt"].clone();
            move || async move { Json(response) }
        }))
        .route(&format!("/repos/{SLUG}/actions/runs/{RUN}/attempts/2"), get({
            let mut response = fixture["attempt"].clone();
            response["run_attempt"] = json!(2);
            response["conclusion"] = json!("failure");
            move || async move { Json(response) }
        }))
        .route(&format!("/repos/{SLUG}/actions/runs/{RUN}"), get({
            let response = fixture["attempt"].clone();
            let current_attempt = current_attempt.clone();
            move || async move {
                let mut response = response;
                let attempt = current_attempt.load(Ordering::Acquire);
                response["run_attempt"] = json!(attempt);
                if attempt == 1 {
                    response["status"] = json!("in_progress");
                    response["conclusion"] = Value::Null;
                } else {
                    response["conclusion"] = json!("failure");
                }
                Json(response)
            }
        }))
        .route(&format!("/repos/{SLUG}/actions/runs/{RUN}/attempts/1/jobs"), get({
            let response = fixture["jobs"].clone();
            let available = available.clone();
            move || async move {
                assert!(available.load(Ordering::Acquire));
                Json(response)
            }
        }))
        .route(&format!("/repos/{SLUG}/actions/runs/{RUN}/artifacts"), get(move || async move {
            Json(json!({"total_count": 1, "artifacts": [metadata]}))
        }))
        .route(&format!("/repos/{SLUG}/contents/lean/targets.json"), get({
            let response = fixture["registry"].clone();
            move |headers: HeaderMap, Query(query): Query<BTreeMap<String, String>>| async move {
                assert_eq!(headers["accept"], "application/vnd.github.raw+json");
                assert_eq!(query["ref"], BASE);
                Json(response)
            }
        }))
        .route(&format!("/repos/{SLUG}/actions/artifacts/123456/zip"), get(move || async move {
            (StatusCode::FOUND, [("location", blob)])
        }))
        .route(&format!("/repos/{SLUG}/pulls/4"), get({
            let response = fixture["fork"]["pull"].clone();
            let canonical_author_available = canonical_author_available.clone();
            move |headers: HeaderMap| async move {
                assert_eq!(headers["authorization"], "Bearer mock-read-token");
                let mut response = response;
                if !canonical_author_available.load(Ordering::Acquire) {
                    response["user"]["id"] = json!(235);
                }
                Json(response)
            }
        }))
        .route("/blob", get(move |headers: HeaderMap| async move {
            assert!(!headers.contains_key("authorization"));
            archive
        }));
    let server = tokio::spawn(async move {
        axum::serve(listener, routes)
            .with_graceful_shutdown(async {
                let _ = shutdown.await;
            })
            .await
            .unwrap();
    });
    let binding = registration();
    let registration_doc = doc! {
        "number": 1_i64, "stage": "ready",
        "target": {"id": TARGET, "digest": DIGEST, "baselineSha": BASE},
        "repository": {"id": REPOSITORY.to_string(), "installationId": "20", "url": format!("https://github.com/{SLUG}")}
    };
    app.store
        .db
        .collection("proofProblems")
        .insert_one(registration_doc)
        .await
        .unwrap();
    let completed = json!({
        "action": "completed", "installation": {"id": 20}, "repository": {"id": REPOSITORY},
        "workflow_run": {"id": RUN, "run_attempt": 1, "workflow_id": WORKFLOW, "repository": {"id": REPOSITORY},
            "status": "completed", "conclusion": "success", "path": PATH, "event": "pull_request"}
    });
    let send_event = |event: &Value| {
        let body = event.to_string();
        let signature = hmac::sign(app.github_webhook_key.as_ref().unwrap(), body.as_bytes());
        let signature: String = signature
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        router(app.clone()).oneshot(
            Request::post("/api/github/webhook")
                .header("x-github-event", "workflow_run")
                .header("x-hub-signature-256", format!("sha256={signature}"))
                .body(Body::from(body))
                .unwrap(),
        )
    };
    let deliver_and_verify = || async {
        let response = send_event(&completed).await.unwrap();
        assert_eq!(response.status(), StatusCode::ACCEPTED);
        crate::proofs::process_pending(&app).await.unwrap();
    };
    let history = || async {
        let response = router(app.clone())
            .oneshot(
                Request::get("/api/v1/problems/1/proofs")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_slice::<Value>(&to_bytes(response.into_body(), 64 * 1024).await.unwrap())
            .unwrap()
    };
    let inbox = app.store.proof_attempts().await.unwrap();
    let key = doc! {"_id": attempt(&binding).key()};
    let pending_reason = || async {
        assert_eq!(history().await["status"], "unproved");
        inbox
            .find_one(key.clone())
            .await
            .unwrap()
            .unwrap()
            .get_str("receiptReason")
            .unwrap()
            .to_owned()
    };
    if delayed {
        available.store(true, Ordering::Release);
        let mut progress = completed.clone();
        progress["action"] = json!("in_progress");
        progress["workflow_run"]["status"] = json!("in_progress");
        progress["workflow_run"]["conclusion"] = Value::Null;
        let mut unrelated = progress.clone();
        unrelated["workflow_run"]["path"] = json!(".github/workflows/build.yml");
        assert_eq!(
            send_event(&unrelated).await.unwrap().status(),
            StatusCode::NO_CONTENT
        );
        assert!(inbox.find_one(key.clone()).await.unwrap().is_none());
        assert_eq!(
            send_event(&progress).await.unwrap().status(),
            StatusCode::ACCEPTED
        );
        let saved = inbox.find_one(key.clone()).await.unwrap().unwrap();
        let source = saved.get_document("workflowSource").unwrap().clone();
        assert!(!saved.contains_key("receiptStatus"));
        assert_eq!(history().await["status"], "unproved");

        current_attempt.store(2, Ordering::Release);
        let mut failed = completed.clone();
        failed["workflow_run"]["run_attempt"] = json!(2);
        failed["workflow_run"]["conclusion"] = json!("failure");
        assert_eq!(
            send_event(&failed).await.unwrap().status(),
            StatusCode::NO_CONTENT
        );
        let mut second_attempt = attempt(&binding);
        second_attempt.attempt = 2;
        assert_eq!(
            process(&app, &second_attempt, None).await.unwrap().reason,
            Some("run_not_successful")
        );
        assert_eq!(history().await["status"], "unproved");

        inbox
            .update_one(key.clone(), doc! {"$unset": {"workflowSource": ""}})
            .await
            .unwrap();
        assert_eq!(
            send_event(&progress).await.unwrap().status(),
            StatusCode::NO_CONTENT
        );
        deliver_and_verify().await;
        assert_eq!(pending_reason().await, "workflow_source_unavailable");
        let mut conflicting = source.clone();
        conflicting
            .get_document_mut("workflowRun")
            .unwrap()
            .get_document_mut("file")
            .unwrap()
            .insert("repositoryFileUrl", "invalid");
        inbox
            .update_one(key.clone(), doc! {"$set": {"workflowSource": conflicting}})
            .await
            .unwrap();
        deliver_and_verify().await;
        assert_eq!(pending_reason().await, "workflow_source_mismatch");
        inbox
            .update_one(key.clone(), doc! {"$set": {"workflowSource": source}})
            .await
            .unwrap();
        deliver_and_verify().await;
        assert_eq!(pending_reason().await, "canonical_pull_request_mismatch");
    } else {
        deliver_and_verify().await;
        assert_eq!(pending_reason().await, "workflow_source_unavailable");
        available.store(true, Ordering::Release);
        deliver_and_verify().await;
        assert_eq!(pending_reason().await, "canonical_pull_request_mismatch");
    }

    canonical_author_available.store(true, Ordering::Release);
    if verdict == "disproved" {
        // Old deployments cached a verified negative receipt without a public record.
        inbox
            .update_one(key.clone(), doc! {"$set": {"receiptStatus": "disproved"}})
            .await
            .unwrap();
        assert_eq!(history().await["status"], "unproved");
    }
    // The HTTP response precedes provider I/O. A fresh application can finish
    // the accepted attempt from MongoDB even when the installation API is slow.
    delay_token.store(true, Ordering::Release);
    tokio::select! {
        response = send_event(&completed) => assert_eq!(response.unwrap().status(), StatusCode::ACCEPTED),
        _ = token_requested.notified() => panic!("webhook waited for GitHub before acknowledging"),
    }
    assert_eq!(history().await["status"], "unproved");
    let mut reopened = Application::new(
        json!({"name":"Lean4Human", "layout":"focus", "theme":"nyx"}),
        &settings,
    )
    .await
    .unwrap();
    Arc::get_mut(&mut reopened)
        .unwrap()
        .problem_provisioner
        .set_test_origin(origin.parse().unwrap());
    let verify = crate::proofs::process_pending(&reopened);
    let unblock = async {
        tokio::time::timeout(Duration::from_secs(5), token_requested.notified())
            .await
            .expect("reopened application did not resume the receipt");
        assert_eq!(history().await["status"], "unproved");
        release_token.notify_one();
    };
    let (processed, ()) = tokio::join!(verify, unblock);
    assert_eq!(processed.unwrap(), 1);
    deliver_and_verify().await;
    let public = history().await;
    assert_eq!(public["status"], verdict);
    assert_eq!(public["proofs"][0]["verdict"], verdict);
    assert_eq!(public["proofs"][0]["proofSha"], HEAD);
    assert!(public["proofs"][0]["runUrl"]
        .as_str()
        .unwrap()
        .ends_with(&format!("/actions/runs/{RUN}/attempts/1")));
    assert_eq!(public["proofs"][0]["pullRequestNumber"], "4");
    assert_eq!(public["proofs"][0]["author"]["githubId"], "234");
    assert_eq!(public["proofs"][0]["author"]["login"], "fixture-author");
    assert_eq!(public["proofs"].as_array().unwrap().len(), 1);
    assert_eq!(
        app.store
            .proof_records()
            .await
            .unwrap()
            .count_documents(doc! {})
            .await
            .unwrap(),
        1
    );
    app.store.db.drop().await.unwrap();
    stop.send(()).unwrap();
    server.await.unwrap();
}
