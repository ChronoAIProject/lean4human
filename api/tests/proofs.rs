use super::*;
use axum::{
    body::{to_bytes, Body},
    http::Request,
};
use mongodb::bson::oid::ObjectId;
use tower::ServiceExt;

const KEY: &str = "test-webhook-key";
const REPOSITORY_KEY: &str = "test-repository-webhook-key";
const REPOSITORY: &str = "9007199254740995";
const INSTALLATION: &str = "9007199254740993";
const RUN_ID: &str = "9007199254740997";
const AUTHOR: &str = "9007199254741001";
const BASELINE: &str = "1111111111111111111111111111111111111111";
const PROOF: &str = "2222222222222222222222222222222222222222";
const DISPROOF: &str = "3333333333333333333333333333333333333333";
const CANONICAL_ID: &str = "L4H-20261202-150401-7A3C-EveryEvenIntegerAboveTwoIsASumOfTwoPrimes";
const WORKFLOW: &str = include_str!("fixtures/proof-workflow.json");
const PULL: &str = include_str!("fixtures/proof-pull.json");

async fn app(settings: &Settings) -> App {
    Application::new(
        json!({"name":"Lean4Human", "layout":"focus", "theme":"nyx"}),
        settings,
    )
    .await
    .unwrap()
}

fn webhook_request(body: &str, signature_body: &str) -> Request<Body> {
    signed_request(body, signature_body, KEY)
}

fn signed_request(body: &str, signature_body: &str, secret: &str) -> Request<Body> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let signature = hmac::sign(&key, signature_body.as_bytes());
    let signature = signature
        .as_ref()
        .iter()
        .fold(String::from("sha256="), |mut value, byte| {
            use std::fmt::Write;
            write!(value, "{byte:02x}").unwrap();
            value
        });
    Request::post("/api/github/webhook")
        .header("x-hub-signature-256", signature)
        .header("x-github-event", "workflow_run")
        .header(
            "x-github-delivery",
            "different-deliveries-may-reference-the-same-attempt",
        )
        .body(Body::from(body.to_owned()))
        .unwrap()
}

async fn status(app: &App, request: Request<Body>) -> StatusCode {
    router(app.clone()).oneshot(request).await.unwrap().status()
}

#[tokio::test]
async fn signature_and_event_identity_are_checked_before_storage() {
    let app = app(&Settings::from([(
        "GITHUB_WEBHOOK_SECRET".into(),
        KEY.into(),
    )]))
    .await;
    assert_eq!(
        status(&app, webhook_request(WORKFLOW, "{}")).await,
        StatusCode::UNAUTHORIZED
    );
    let mut duplicate = webhook_request(WORKFLOW, WORKFLOW);
    let signature = duplicate.headers()["x-hub-signature-256"].clone();
    duplicate
        .headers_mut()
        .append("x-hub-signature-256", signature);
    assert_eq!(status(&app, duplicate).await, StatusCode::UNAUTHORIZED);
    let mut unrelated = webhook_request("{}", "{}");
    unrelated
        .headers_mut()
        .insert("x-github-event", "ping".parse().unwrap());
    assert_eq!(status(&app, unrelated).await, StatusCode::NO_CONTENT);

    for invalid_body in [
        "[]".to_owned(),
        WORKFLOW.replace("{ \"id\": 9007199254740993 }", "[9007199254740993]"),
        format!(
            r#"{{"unused":{}0{} }}"#,
            "[".repeat(MAX_WORKFLOW_DEPTH),
            "]".repeat(MAX_WORKFLOW_DEPTH)
        ),
        format!("{WORKFLOW}{{}}"),
        WORKFLOW.replace("\"completed\"", "42"),
        WORKFLOW.replace(
            "\"installation\": { \"id\": 9007199254740993 }",
            "\"installation\": null",
        ),
        WORKFLOW.replace("\"id\": 9007199254740993", "\"id\": \"9007199254740993\""),
        WORKFLOW.replace(
            "\"run_attempt\": 1",
            "\"run_attempt\": 1, \"run_attempt\": 2",
        ),
    ] {
        assert_eq!(
            status(&app, webhook_request(&invalid_body, "{}")).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            status(&app, webhook_request(&invalid_body, &invalid_body)).await,
            StatusCode::BAD_REQUEST
        );
    }
    let oversized = " ".repeat(25 * 1024 * 1024 + 1);
    assert_eq!(
        status(&app, webhook_request(&oversized, &oversized)).await,
        StatusCode::PAYLOAD_TOO_LARGE
    );

    let mut body: Value = serde_json::from_str(WORKFLOW).unwrap();
    body["workflow_run"]["repository"]["id"] = json!(7);
    let mismatch = body.to_string();
    assert_eq!(
        status(&app, webhook_request(&mismatch, &mismatch)).await,
        StatusCode::BAD_REQUEST
    );
    body["workflow_run"]["conclusion"] = json!("failure");
    let failure = body.to_string();
    assert_eq!(
        status(&app, webhook_request(&failure, &failure)).await,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn github_pull_author_comes_from_the_base_repository_and_survives_closed_pr() {
    let (base, mock) = mock_pull().await;
    let http = reqwest::Client::new();
    let endpoint = format!("{base}/pulls/25");
    let author = pull_author(&http, &endpoint, REPOSITORY, "25")
        .await
        .unwrap();
    assert_eq!(
        (author.github_id.as_str(), author.login.as_str()),
        (AUTHOR, "fork-author")
    );
    assert!(pull_author(&http, &endpoint, "87", "25").await.is_none());
    assert!(pull_author(&http, &endpoint, REPOSITORY, "26")
        .await
        .is_none());
    assert!(
        pull_author(&http, &format!("{base}/missing"), REPOSITORY, "25")
            .await
            .is_none()
    );
    mock.abort();
    assert!(mock.await.unwrap_err().is_cancelled());
}

async fn mock_pull() -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let mock = tokio::spawn(async move {
        axum::serve(
            listener,
            Router::new().route(
                "/pulls/25",
                get(|| async { Json(serde_json::from_str::<Value>(PULL).unwrap()) }),
            ),
        )
        .await
        .unwrap();
    });
    (base, mock)
}

fn mongo_settings() -> Settings {
    Settings::from([
        ("GITHUB_WEBHOOK_SECRET".into(), KEY.into()),
        (
            "GITHUB_REPOSITORY_WEBHOOK_SECRET".into(),
            REPOSITORY_KEY.into(),
        ),
        (
            "MONGODB_URI".into(),
            env::var("TEST_MONGODB_URI").expect("set TEST_MONGODB_URI"),
        ),
        (
            "MONGODB_DATABASE".into(),
            format!("lean4human_proof_test_{}", ObjectId::new()),
        ),
    ])
}

async fn read(app: &App, path: &str) -> (StatusCode, Value) {
    let (parts, body) = router(app.clone())
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap()
        .into_parts();
    let bytes = to_bytes(body, 1 << 20).await.unwrap();
    (parts.status, serde_json::from_slice(&bytes).unwrap())
}

fn ready_problem(problem_id: &str) -> Document {
    doc! {
        "problemId": problem_id,
        "stage": "ready",
        "repository": {
            "id": REPOSITORY,
            "installationId": INSTALLATION,
            "url": format!("https://github.com/example/{problem_id}")
        },
        "target": { "id": "P", "digest": "sha256:fixture", "baselineSha": BASELINE }
    }
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn durable_intake_binds_installation_repository_target_and_exact_run_attempt() {
    let settings = mongo_settings();
    let portal = app(&settings).await;
    let mut retired = ready_problem(CANONICAL_ID);
    retired.remove("problemId");
    retired.insert("number", 1_i64);
    portal
        .store
        .db
        .collection::<Document>("proofProblems")
        .insert_one(retired)
        .await
        .unwrap();
    assert_eq!(
        status(&portal, webhook_request(WORKFLOW, WORKFLOW)).await,
        StatusCode::NO_CONTENT
    );
    portal
        .store
        .db
        .collection::<Document>("proofProblems")
        .insert_one(ready_problem(CANONICAL_ID))
        .await
        .unwrap();

    let mut wrong: Value = serde_json::from_str(WORKFLOW).unwrap();
    wrong["installation"]["id"] = json!(901);
    let wrong = wrong.to_string();
    assert_eq!(
        status(&portal, webhook_request(&wrong, &wrong)).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        status(&portal, signed_request(&wrong, &wrong, REPOSITORY_KEY)).await,
        StatusCode::NO_CONTENT
    );

    let mut hook: Value = serde_json::from_str(WORKFLOW).unwrap();
    hook.as_object_mut().unwrap().remove("installation");
    let body = hook.to_string();
    assert_eq!(
        status(&portal, webhook_request(&body, &body)).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        status(&portal, signed_request(&body, "{}", REPOSITORY_KEY)).await,
        StatusCode::UNAUTHORIZED
    );
    hook["repository"]["id"] = json!(42);
    hook["workflow_run"]["repository"]["id"] = json!(42);
    let unregistered = hook.to_string();
    assert_eq!(
        status(
            &portal,
            signed_request(&unregistered, &unregistered, REPOSITORY_KEY)
        )
        .await,
        StatusCode::NO_CONTENT
    );

    assert_eq!(
        status(&portal, signed_request(&body, &body, REPOSITORY_KEY)).await,
        StatusCode::ACCEPTED
    );
    let snapshot = portal
        .store
        .proof_attempts()
        .await
        .unwrap()
        .find_one(doc! {"runId": RUN_ID, "runAttempt": 1_i64})
        .await
        .unwrap()
        .unwrap();
    assert_eq!(snapshot.get_str("installationId").unwrap(), INSTALLATION);
    assert_eq!(
        status(&portal, signed_request(WORKFLOW, WORKFLOW, REPOSITORY_KEY)).await,
        StatusCode::ACCEPTED
    );

    let mut attempts = serde_json::from_str::<Value>(WORKFLOW).unwrap();
    let mut redelivery = webhook_request(WORKFLOW, WORKFLOW);
    redelivery
        .headers_mut()
        .insert("x-github-delivery", "new-delivery".parse().unwrap());
    let (first, second, third) = tokio::join!(
        status(&portal, webhook_request(WORKFLOW, WORKFLOW)),
        status(&portal, redelivery),
        status(&portal, signed_request(&body, &body, REPOSITORY_KEY))
    );
    assert_eq!(
        (first, second, third),
        (
            StatusCode::ACCEPTED,
            StatusCode::ACCEPTED,
            StatusCode::ACCEPTED
        )
    );

    attempts["workflow_run"]["run_attempt"] = json!(2);
    let retry = attempts.to_string();
    assert_eq!(
        status(&portal, webhook_request(&retry, &retry)).await,
        StatusCode::ACCEPTED
    );
    let reopened = app(&settings).await;
    let inbox = reopened.store.proof_attempts().await.unwrap();
    assert_eq!(inbox.count_documents(doc! {}).await.unwrap(), 2);
    let saved = inbox
        .find_one(doc! {"runId": RUN_ID, "runAttempt": 1_i64})
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved.get_str("installationId").unwrap(), INSTALLATION);
    assert_eq!(saved.get_str("repositoryId").unwrap(), REPOSITORY);
    assert_eq!(saved.get_str("problemId").unwrap(), CANONICAL_ID);
    assert!(!saved.contains_key("problemNumber"));
    assert_eq!(saved.get_str("targetId").unwrap(), "P");
    assert_eq!(saved.get_str("targetDigest").unwrap(), "sha256:fixture");
    assert_eq!(saved.get_str("baselineSha").unwrap(), BASELINE);
    assert_eq!(saved.get_str("workflowId").unwrap(), "9007199254740999");
    assert!(!saved.contains_key("sender"));
    assert!(!saved.contains_key("proofSha"));
    assert_eq!(
        read(
            &reopened,
            &format!("/api/v1/problems/{CANONICAL_ID}/proofs")
        )
        .await,
        (
            StatusCode::OK,
            json!({"status":"unproved","proofs":[],"nextCursor":null})
        )
    );

    portal.store.db.drop().await.unwrap();
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn history_keeps_verified_commit_and_author_and_hides_unready_or_wrong_target() {
    let app = app(&mongo_settings()).await;
    let ready = ready_problem(CANONICAL_ID);
    let draft_id = CANONICAL_ID.replace("7A3C", "7A3D");
    let mut draft = ready_problem(&draft_id);
    draft.insert("stage", "draft");
    app.store
        .db
        .collection::<Document>("proofProblems")
        .insert_many([ready.clone(), draft])
        .await
        .unwrap();

    // Seed a portal-owned record after the future provider boundary. This test
    // supplies no inbound receipt and makes no claim about the template CI.
    let mut verified = Registration::read(&ready).unwrap().proof_filter();
    verified.extend(doc! {
        "verdict": "proved",
        "proofSha": PROOF,
        "runId": RUN_ID,
        "runAttempt": 1_i64,
        "pullRequestNumber": "25",
        "author": { "githubId": AUTHOR, "login": "fork-author" }
    });
    app.store.proof_records().await.unwrap();
    let records = app.store.db.collection::<Document>("proofRecords");
    records.insert_one(&verified).await.unwrap();
    assert!(records.insert_one(&verified).await.is_err());

    let mut stale = verified.clone();
    stale.insert("targetDigest", "sha256:older");
    records.insert_one(stale).await.unwrap();

    let mut failed: Value = serde_json::from_str(WORKFLOW).unwrap();
    failed["workflow_run"]["conclusion"] = json!("failure");
    failed["workflow_run"]["run_attempt"] = json!(2);
    let failed = failed.to_string();
    assert_eq!(
        status(&app, webhook_request(&failed, &failed)).await,
        StatusCode::NO_CONTENT
    );

    let path = format!("/api/v1/problems/{CANONICAL_ID}/proofs");
    let (status, history) = read(&app, &path).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(history["status"], "proved");
    assert_eq!(history["proofs"].as_array().unwrap().len(), 1);
    let proof = &history["proofs"][0];
    assert_eq!(proof["verdict"], "proved");
    assert_eq!(proof["proofSha"], PROOF);
    assert_eq!(
        proof["runUrl"],
        format!("https://github.com/example/{CANONICAL_ID}/actions/runs/{RUN_ID}/attempts/1")
    );
    assert_eq!(
        proof["pullRequestUrl"],
        format!("https://github.com/example/{CANONICAL_ID}/pull/25")
    );
    assert_eq!(proof["author"]["githubId"], AUTHOR);
    assert_eq!(proof["author"]["login"], "fork-author");
    for retired in ["1", "L4H-000001"] {
        assert_eq!(
            read(&app, &format!("/api/v1/problems/{retired}/proofs"))
                .await
                .0,
            StatusCode::NOT_FOUND
        );
    }

    let (_, final_page) = read(&app, &format!("{path}?after={PROOF}")).await;
    assert_eq!(
        final_page,
        json!({"status":"proved","proofs":[],"nextCursor":null})
    );
    assert_eq!(
        read(&app, &format!("/api/v1/problems/{draft_id}/proofs"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    app.store.db.drop().await.unwrap();
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn canonical_history_reports_conflict_across_pages_only_for_the_pinned_target() {
    let settings = mongo_settings();
    let portal = app(&settings).await;
    let ready = ready_problem(CANONICAL_ID);
    let mut draft = ready.clone();
    let draft_id = CANONICAL_ID.replace("7A3C", "7A3D");
    draft.insert("problemId", &draft_id);
    draft.insert("stage", "draft");
    portal
        .store
        .db
        .collection::<Document>("proofProblems")
        .insert_many([ready.clone(), draft])
        .await
        .unwrap();
    let binding = Registration::read(&ready).unwrap().proof_filter();
    let evidence = doc! {
        "proofSha": DISPROOF, "verdict": "disproved", "runId": RUN_ID, "runAttempt": 1_i64,
        "pullRequestNumber": "25", "author": {"githubId": AUTHOR, "login": "fork-author"}
    };
    let mut malformed = binding.clone();
    malformed.extend(evidence.clone());
    malformed.insert("proofSha", "4444444444444444444444444444444444444444");
    malformed.remove("runAttempt");
    let mut wrong_installation = binding.clone();
    wrong_installation.extend(evidence.clone());
    wrong_installation.insert("proofSha", "5555555555555555555555555555555555555555");
    wrong_installation.insert("installationId", "123");
    let records = portal.store.db.collection::<Document>("proofRecords");
    records
        .insert_many([malformed, wrong_installation])
        .await
        .unwrap();

    let path = format!("/api/v1/problems/{CANONICAL_ID}/proofs");
    assert_eq!(read(&portal, &path).await.1["status"], "unproved");
    for missing in [CANONICAL_ID.replace("Every", "every"), draft_id] {
        assert_eq!(
            read(&portal, &format!("/api/v1/problems/{missing}/proofs"))
                .await
                .0,
            StatusCode::NOT_FOUND
        );
    }

    portal
        .store
        .insert_verified_proof(binding.clone(), evidence.clone())
        .await
        .unwrap();
    let mut retry = evidence.clone();
    retry.insert("runAttempt", 2_i64);
    portal
        .store
        .insert_verified_proof(binding.clone(), retry)
        .await
        .unwrap();
    let mut invalid = evidence.clone();
    invalid.insert("verdict", "proved");
    assert!(portal
        .store
        .insert_verified_proof(binding.clone(), invalid)
        .await
        .is_err());

    let reopened = app(&settings).await;
    let (code, history) = read(&reopened, &path).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(history["status"], "disproved");
    assert_eq!(history["proofs"].as_array().unwrap().len(), 1);
    assert_eq!(history["proofs"][0]["verdict"], "disproved");
    assert_eq!(history["proofs"][0]["runAttempt"], 1);
    assert_eq!(history["proofs"][0]["author"]["githubId"], AUTHOR);

    let mut proof = evidence;
    proof.insert("verdict", "proved");
    proof.insert("proofSha", PROOF);
    proof.insert("runId", "2");
    portal
        .store
        .insert_verified_proof(binding, proof)
        .await
        .unwrap();
    let (_, history) = read(&reopened, &path).await;
    assert_eq!(history["status"], "conflicting");
    assert_eq!(history["proofs"].as_array().unwrap().len(), 2);
    assert_eq!(history["proofs"][0]["verdict"], "proved");
    assert_eq!(history["proofs"][1]["verdict"], "disproved");
    let (_, page) = read(&reopened, &format!("{path}?after={PROOF}")).await;
    assert_eq!(page["status"], "conflicting");
    assert_eq!(page["proofs"].as_array().unwrap().len(), 1);
    assert_eq!(page["proofs"][0]["verdict"], "disproved");
    let (_, page) = read(&reopened, &format!("{path}?after={DISPROOF}")).await;
    assert_eq!(
        page,
        json!({"status":"conflicting","proofs":[],"nextCursor":null})
    );
    portal.store.db.drop().await.unwrap();
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn attribution_can_arrive_later_without_changing_proof_identity() {
    let app = app(&mongo_settings()).await;
    let registration = Registration::read(&ready_problem(CANONICAL_ID)).unwrap();
    let records = app.store.proof_records().await.unwrap();
    let mut verified = registration.proof_filter();
    verified.extend(doc! {
        "verdict": "proved",
        "proofSha": PROOF,
        "runId": RUN_ID,
        "runAttempt": 1_i64,
        "pullRequestNumber": "25"
    });
    app.store
        .db
        .collection::<Document>("proofRecords")
        .insert_one(verified)
        .await
        .unwrap();
    let filter = registration.proof_filter();
    let mut proof = records.find_one(filter.clone()).await.unwrap().unwrap();
    let (base, mock) = mock_pull().await;
    let now = DateTime::now();
    let endpoint = format!("{base}/pulls/25");
    refresh_author(
        records,
        &app.http,
        &format!("{base}/missing"),
        &registration,
        &mut proof,
        now,
    )
    .await;
    assert!(proof.author.is_none());

    refresh_author(
        records,
        &app.http,
        &endpoint,
        &registration,
        &mut proof,
        now,
    )
    .await;
    assert!(proof.author.is_none());

    let later = DateTime::from_millis(now.timestamp_millis() + AUTHOR_RETRY_MS);
    refresh_author(
        records,
        &app.http,
        &endpoint,
        &registration,
        &mut proof,
        later,
    )
    .await;
    let persisted = records.find_one(filter).await.unwrap().unwrap();
    assert_eq!(persisted.author.unwrap().github_id, AUTHOR);
    assert_eq!(persisted.proof_sha, PROOF);
    assert_eq!(persisted.run_attempt, Some(1));
    assert!(persisted.author_retry_at.is_none());
    mock.abort();
    assert!(mock.await.unwrap_err().is_cancelled());
    app.store.db.drop().await.unwrap();
}
