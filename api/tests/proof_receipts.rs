use super::*;
use axum::{
    body::{to_bytes, Body},
    http::Request,
};
use mongodb::bson::oid::ObjectId;
use std::{
    io::Write,
    sync::{
        atomic::{AtomicBool, Ordering},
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
        number: 1,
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

fn archive(fixture: &Value, verdict: &str, log: &[u8]) -> Vec<u8> {
    let identity = json!({
        "repository": SLUG, "pull_request": 4, "contributor": "fixture-author",
        "contributor_id": 234, "base": BASE, "head": HEAD, "harness_revision": CHECKER
    });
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
        .check_source(&run, serde_json::from_value(source.clone()).unwrap())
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
            .check_source(&run, serde_json::from_value(changed).unwrap())
            .is_err());
    }
    let pull = attempt.check_pull(&run).unwrap();
    let registry = || serde_json::from_value(fixture["registry"].clone()).unwrap();
    for (verdict, expected) in [("proved", true), ("disproved", false)] {
        let archive = archive(&fixture, verdict, b"original kernel result");
        assert_eq!(
            check_archive(&attempt, &run, pull, registry(), &archive)
                .unwrap()
                .is_some(),
            expected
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

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn signed_webhook_retries_and_publishes_only_the_verified_evidence() {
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
    let fixture: Value = serde_json::from_str(MOCK).unwrap();
    let archive = archive(&fixture, "proved", b"original kernel result");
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
    let routes = Router::new()
        .route("/app/installations/20/access_tokens", post(|Json(body): Json<Value>| async move {
            assert_eq!(body, json!({
                "repository_ids": [REPOSITORY],
                "permissions": {"actions": "read", "checks": "read", "contents": "read"}
            }));
            (StatusCode::CREATED, Json(json!({"token": "mock-read-token"})))
        }))
        .route("/graphql", post({
            let response = fixture["source"].clone();
            let available = available.clone();
            move |headers: HeaderMap, Json(body): Json<Value>| {
                assert_eq!(body["variables"]["suite"], "CS_kwDOWDb1jc8AAAAdc_cekQ");
                assert_eq!(headers["authorization"], "Bearer mock-read-token");
                let mut response = response.clone();
                if !available.load(Ordering::Acquire) {
                    response["data"]["node"]["workflowRun"]["file"] = Value::Null;
                }
                async { Json(response) }
            }
        }))
        .route(&format!("/repos/{SLUG}/actions/runs/{RUN}/attempts/1"), get({
            let response = fixture["attempt"].clone();
            move || async move { Json(response) }
        }))
        .route(&format!("/repos/{SLUG}/actions/runs/{RUN}/attempts/1/jobs"), get({
            let response = fixture["jobs"].clone();
            move || async move { Json(response) }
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
    let body = json!({
        "action": "completed", "installation": {"id": 20}, "repository": {"id": REPOSITORY},
        "workflow_run": {"id": RUN, "run_attempt": 1, "workflow_id": WORKFLOW, "repository": {"id": REPOSITORY},
            "status": "completed","conclusion": "success"}
    }).to_string();
    let signature = hmac::sign(app.github_webhook_key.as_ref().unwrap(), body.as_bytes());
    let signature: String = signature
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let send = || {
        router(app.clone()).oneshot(
            Request::post("/api/github/webhook")
                .header("x-github-event", "workflow_run")
                .header("x-hub-signature-256", format!("sha256={signature}"))
                .body(Body::from(body.clone()))
                .unwrap(),
        )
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
    assert_eq!(send().await.unwrap().status(), StatusCode::ACCEPTED);
    assert_eq!(history().await["status"], "unproved");
    let saved = app
        .store
        .proof_attempts()
        .await
        .unwrap()
        .find_one(doc! {"_id": attempt(&binding).key()})
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        saved.get_str("receiptReason").unwrap(),
        "workflow_source_unavailable"
    );

    available.store(true, Ordering::Release);
    assert_eq!(send().await.unwrap().status(), StatusCode::ACCEPTED);
    assert_eq!(send().await.unwrap().status(), StatusCode::ACCEPTED);
    let public = history().await;
    assert_eq!(public["status"], "proved");
    assert_eq!(public["proofs"][0]["proofSha"], HEAD);
    assert_eq!(public["proofs"][0]["author"]["githubId"], "234");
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
