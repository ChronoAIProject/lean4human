use super::*;
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query},
};
use futures_util::TryStreamExt;
use mongodb::bson::{doc, serialize_to_document, DateTime, Document};
use mongodb::Collection;
use ring::hmac;
use serde::de::{value::MapAccessDeserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};

mod receipt;

const MAX_WORKFLOW_BODY: usize = 25 * 1024 * 1024;
const MAX_WORKFLOW_DEPTH: usize = 64;
const INBOX_RETENTION_MS: i64 = 90 * 24 * 60 * 60 * 1_000;
const AUTHOR_RETRY_MS: i64 = 15 * 60 * 1_000;
const PAGE_SIZE: usize = 50;
const PROOF_SHA_PATTERN: &str = r"^[0-9a-f]{40}([0-9a-f]{24})?\z";
const GITHUB_ID_PATTERN: &str = r"^[1-9][0-9]{0,19}\z";
const WEBHOOK_UNAVAILABLE: ApiError = ApiError(
    StatusCode::SERVICE_UNAVAILABLE,
    "github_webhook_unavailable",
);
const BAD_SIGNATURE: ApiError = ApiError(StatusCode::UNAUTHORIZED, "invalid_github_signature");
const BAD_REGISTRY: ApiError = ApiError(
    StatusCode::SERVICE_UNAVAILABLE,
    "invalid_proof_registration",
);

#[derive(Deserialize)]
struct GithubId {
    id: u64,
}

#[derive(Deserialize)]
struct WorkflowEvent {
    action: String,
    #[serde(default, deserialize_with = "present_object")]
    installation: Option<Object<GithubId>>,
    repository: Object<GithubId>,
    workflow_run: Object<WorkflowRun>,
}

#[derive(Deserialize)]
struct WorkflowRun {
    id: u64,
    run_attempt: i64,
    workflow_id: u64,
    repository: Object<GithubId>,
    status: String,
    conclusion: Option<String>,
    path: Option<String>,
    event: Option<String>,
    head_branch: Option<String>,
    head_sha: Option<String>,
    head_repository: Option<Object<GithubId>>,
}

// Serde's derived struct visitor also accepts positional sequences. The webhook
// contract permits named JSON objects for each field that represents an object.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> std::result::Result<Self, D::Error> {
        struct ObjectVisitor<T>(std::marker::PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
            type Value = Object<T>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a JSON object")
            }

            fn visit_map<M: MapAccess<'de>>(
                self,
                map: M,
            ) -> std::result::Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }

        input.deserialize_map(ObjectVisitor(std::marker::PhantomData))
    }
}

fn present_object<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> std::result::Result<Option<Object<T>>, D::Error> {
    Object::deserialize(input).map(Some)
}

fn parse_event<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T> {
    if body.len() > MAX_WORKFLOW_BODY {
        return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"));
    }
    let malformed = invalid("invalid_github_workflow_event");
    let body = std::str::from_utf8(body).map_err(|_| malformed)?;
    // GitHub adds fields independently of this consumer. Bound their nesting
    // as well, then let serde validate JSON syntax and the fields we consume.
    let mut depth = 0_usize;
    let mut quoted = false;
    let mut escaped = false;
    for byte in body.bytes() {
        if quoted {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => quoted = false,
                _ => {}
            }
        } else {
            match byte {
                b'"' => quoted = true,
                b'{' | b'[' => {
                    depth += 1;
                    if depth > MAX_WORKFLOW_DEPTH {
                        return Err(malformed);
                    }
                }
                b'}' | b']' => depth = depth.checked_sub(1).ok_or(malformed)?,
                _ => {}
            }
        }
    }
    let mut input = serde_json::Deserializer::from_str(body);
    let Object(event) = Object::deserialize(&mut input).map_err(|_| malformed)?;
    input.end().map_err(|_| malformed)?;
    Ok(event)
}

struct Registration {
    number: Option<i64>,
    research_id: String,
    formal_version_id: String,
    installation_id: String,
    repository_id: String,
    target_id: String,
    target_digest: String,
    target_kind: String,
    source_delivered: bool,
    baseline_sha: String,
}

pub(crate) fn publication_ids(
    claim: Option<&str>,
    formal: Option<&str>,
    number: Option<i64>,
) -> Option<(String, String)> {
    use crate::research_ids::ResearchId;
    if let (Some(claim), Some(formal)) = (claim, formal) {
        let c = ResearchId::parse(claim)?;
        let f = ResearchId::parse(formal)?;
        if c.kind != "claim" || c.version.is_some() || f.kind != "formal" || f.version.is_none() {
            return None;
        }
        if number.is_some_and(|n| n <= 0 || c.namespace != "1" || c.serial != n.to_string()) {
            return None;
        }
        return Some((claim.to_owned(), formal.to_owned()));
    }
    let n = number.filter(|n| *n > 0 && claim.is_none() && formal.is_none())?;
    Some((
        format!("l4h:1:1:claim:{n}"),
        format!("l4h:1:1:formal:{n}@1"),
    ))
}

impl Registration {
    fn read(problem: &Document) -> Result<Self> {
        let repository = problem
            .get_document("repository")
            .map_err(|_| BAD_REGISTRY)?;
        let target = problem.get_document("target").map_err(|_| BAD_REGISTRY)?;
        let number = problem.get_i64("number").ok();
        let (research_id, formal_version_id) = publication_ids(
            problem.get_str("researchId").ok(),
            problem.get_str("formalVersionId").ok(),
            number,
        )
        .ok_or(BAD_REGISTRY)?;
        let baseline_sha = registered_str(target, "baselineSha")?;
        if !sha(baseline_sha) {
            return Err(BAD_REGISTRY);
        }

        Ok(Self {
            number,
            research_id,
            formal_version_id,
            installation_id: stored_id(repository, "installationId")?,
            repository_id: stored_id(repository, "id")?,
            target_id: registered_str(target, "id")?.to_owned(),
            target_digest: registered_str(target, "digest")?.to_owned(),
            target_kind: target.get_str("kind").unwrap_or("open-question").to_owned(),
            source_delivered: problem.contains_key("sourceDelivery"),
            baseline_sha: baseline_sha.to_owned(),
        })
    }

    fn pins(&self) -> Document {
        doc! {"researchId": &self.research_id, "formalVersionId": &self.formal_version_id}
    }

    fn historical_pin(&self) -> bool {
        self.number
            .is_some_and(|n| self.formal_version_id == format!("l4h:1:1:formal:{n}@1"))
    }

    fn pinned_proofs(&self) -> Document {
        pinned_filter(
            self.proof_filter(),
            self.number,
            &self.research_id,
            &self.formal_version_id,
        )
    }

    fn proof_filter(&self) -> Document {
        proof_binding(
            &self.installation_id,
            &self.repository_id,
            &self.target_id,
            &self.target_digest,
            &self.baseline_sha,
        )
    }
}

pub(crate) fn pinned_filter(
    mut filter: Document,
    number: Option<i64>,
    claim: &str,
    formal: &str,
) -> Document {
    let pins = doc! {"researchId": claim, "formalVersionId": formal};
    if number.is_some_and(|n| {
        claim == format!("l4h:1:1:claim:{n}") && formal == format!("l4h:1:1:formal:{n}@1")
    }) {
        filter.insert(
            "$or",
            [
                pins,
                doc! {"researchId": {"$exists": false}, "formalVersionId": {"$exists": false}},
            ],
        );
    } else {
        filter.extend(pins);
    }
    filter
}

pub(crate) fn proof_pin_match(
    claim: &str,
    formal: &str,
    number: &str,
    proof_claim: &str,
    proof_formal: &str,
) -> Document {
    let decimal =
        doc! {"$convert": {"input": number, "to": "string", "onError": null, "onNull": null}};
    let old_claim = doc! {"$concat": ["l4h:1:1:claim:", &decimal]};
    let old_formal = doc! {"$concat": ["l4h:1:1:formal:", decimal, "@1"]};
    doc! {"$let": {"vars": {
        "boundClaim": {"$ifNull": [claim, &old_claim]}, "boundFormal": {"$ifNull": [formal, &old_formal]}
    }, "in": {"$or": [
        {"$and": [{"$eq": [{"$type": proof_claim}, "string"]}, {"$eq": [proof_claim, "$$boundClaim"]},
                  {"$eq": [proof_formal, "$$boundFormal"]}]},
        {"$and": [{"$eq": [{"$type": proof_claim}, "missing"]}, {"$eq": [{"$type": proof_formal}, "missing"]},
                  {"$eq": [{"$type": number}, "long"]}, {"$eq": ["$$boundClaim", old_claim]}, {"$eq": ["$$boundFormal", old_formal]}]}
    ]}}}
}

pub(crate) fn proof_binding(
    installation_id: &str,
    repository_id: &str,
    target_id: &str,
    target_digest: &str,
    baseline_sha: &str,
) -> Document {
    doc! {
        "installationId": installation_id,
        "repositoryId": repository_id,
        "targetId": target_id,
        "targetDigest": target_digest,
        "baselineSha": baseline_sha
    }
}

pub(crate) fn positive_proofs(mut filter: Document) -> Document {
    // BSON schema checks scalar types, including when a stored field is an array.
    filter.insert(
        "$jsonSchema",
        doc! {
            "required": ["verdict", "proofSha", "installationId", "repositoryId", "targetId",
                         "targetDigest", "baselineSha"],
            "properties": {
                "verdict": {"enum": ["proved"]},
                "proofSha": {"bsonType": "string", "pattern": PROOF_SHA_PATTERN},
                "installationId": {"bsonType": "string", "pattern": GITHUB_ID_PATTERN},
                "repositoryId": {"bsonType": "string", "pattern": GITHUB_ID_PATTERN},
                "targetId": {"bsonType": "string", "minLength": 1},
                "targetDigest": {"bsonType": "string", "minLength": 1},
                "baselineSha": {"bsonType": "string", "pattern": PROOF_SHA_PATTERN},
                "runUrl": {"bsonType": ["string", "null"]},
                "pullRequestNumber": {"bsonType": ["string", "null"], "pattern": GITHUB_ID_PATTERN}
            },
            "oneOf": [
                {
                    "required": ["runId", "runAttempt"],
                    "properties": {
                        "runId": {"bsonType": "string", "pattern": GITHUB_ID_PATTERN},
                        "runAttempt": {"bsonType": ["int", "long"], "minimum": 1_i64}
                    }
                },
                {"properties": {"runId": {"bsonType": "null"}, "runAttempt": {"bsonType": "null"}}}
            ]
        },
    );
    filter
}

pub(crate) fn proof_lookup_filter() -> Document {
    let mut equality = proof_binding(
        "$$installation",
        "$$repo",
        "$$target",
        "$$digest",
        "$$baseline",
    )
    .into_iter()
    .map(|(field, binding)| doc! {"$eq": [format!("${field}"), binding]})
    .collect::<Vec<_>>();
    equality.push(proof_pin_match(
        "$$claim",
        "$$formal",
        "$$number",
        "$researchId",
        "$formalVersionId",
    ));
    positive_proofs(doc! {"$expr": {"$and": equality}})
}

fn registered_str<'a>(doc: &'a Document, field: &str) -> Result<&'a str> {
    doc.get_str(field)
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or(BAD_REGISTRY)
}

fn decimal(value: &str) -> bool {
    !value.starts_with('0')
        && value.parse::<u64>().is_ok()
        && value.bytes().all(|b| b.is_ascii_digit())
}

fn stored_id(doc: &Document, field: &str) -> Result<String> {
    let id = registered_str(doc, field)?;
    if decimal(id) {
        Ok(id.to_owned())
    } else {
        Err(BAD_REGISTRY)
    }
}

pub(crate) fn sha(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn verify_signature(key: &hmac::Key, headers: &HeaderMap, body: &[u8]) -> Result<()> {
    let mut signatures = headers.get_all("x-hub-signature-256").iter();
    let value = signatures
        .next()
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("sha256="))
        .filter(|value| value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(BAD_SIGNATURE)?;
    if signatures.next().is_some() {
        return Err(BAD_SIGNATURE);
    }

    let mut signature = [0u8; 32];
    for (i, byte) in signature.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16).map_err(|_| BAD_SIGNATURE)?;
    }
    hmac::verify(key, body, &signature).map_err(|_| BAD_SIGNATURE)
}

async fn webhook(State(app): State<App>, headers: HeaderMap, body: Bytes) -> Result<StatusCode> {
    if body.len() > MAX_WORKFLOW_BODY {
        return Err(ApiError(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large"));
    }
    let app_signature = app
        .github_webhook_key
        .as_ref()
        .is_some_and(|key| verify_signature(key, &headers, &body).is_ok());
    let repository_signature = app
        .github_repository_webhook_key
        .as_ref()
        .is_some_and(|key| verify_signature(key, &headers, &body).is_ok());
    if !app_signature && !repository_signature {
        if app.github_webhook_key.is_none() && app.github_repository_webhook_key.is_none() {
            return Err(WEBHOOK_UNAVAILABLE);
        }
        return Err(BAD_SIGNATURE);
    }

    let event_type = headers.get("x-github-event").and_then(|v| v.to_str().ok());
    if event_type == Some("repository") {
        #[derive(Deserialize)]
        struct RepositoryEvent {
            action: String,
            repository: Object<GithubId>,
            #[serde(default, deserialize_with = "present_object")]
            installation: Option<Object<GithubId>>,
        }
        let event: RepositoryEvent = parse_event(&body)?;
        if event.action != "renamed"
            || event.repository.0.id == 0
            || (event.installation.is_none() && !repository_signature)
        {
            return Ok(StatusCode::NO_CONTENT);
        }
        let updated = app
            .problem_provisioner
            .repository_renamed(event.repository.0.id, event.installation.map(|i| i.0.id))
            .await
            .map_err(|_| WEBHOOK_UNAVAILABLE)?;
        return Ok(if updated {
            StatusCode::ACCEPTED
        } else {
            StatusCode::NO_CONTENT
        });
    }
    if event_type != Some("workflow_run") {
        return Ok(StatusCode::NO_CONTENT);
    }
    let event: WorkflowEvent = parse_event(&body)?;
    let Object(run) = event.workflow_run;
    let repository_id = event.repository.0.id;
    let capture_source = event.action == "in_progress"
        && run.status == "in_progress"
        && receipt::is_proof_workflow(run.path.as_deref(), run.event.as_deref());
    let completed = event.action == "completed"
        && run.status == "completed"
        && run.conclusion.as_deref() == Some("success");
    if !capture_source && !completed {
        return Ok(StatusCode::NO_CONTENT);
    }
    if run.id == 0
        || run.run_attempt <= 0
        || run.workflow_id == 0
        || repository_id == 0
        || run.repository.0.id != repository_id
        || event
            .installation
            .as_ref()
            .is_some_and(|installation| installation.0.id == 0)
    {
        return Err(invalid("invalid_github_workflow_identity"));
    }

    if event.installation.is_none() && !repository_signature {
        return Ok(StatusCode::NO_CONTENT);
    }

    if run.path.as_deref() == Some(provisioning::PUBLISH_WORKFLOW) {
        let (Some(head), Some(trigger @ ("workflow_run" | "workflow_dispatch"))) = (
            run.head_sha.as_deref().filter(|head| sha(head)),
            run.event.as_deref(),
        ) else {
            return Ok(StatusCode::NO_CONTENT);
        };
        if !repository_signature
            || run.head_branch.as_deref() != Some("main")
            || run.head_repository.as_ref().map(|repo| repo.0.id) != Some(repository_id)
        {
            return Ok(StatusCode::NO_CONTENT);
        }
        let completed = app.problem_provisioner.publisher_completed(
            repository_id,
            event.installation.map(|installation| installation.0.id),
            provisioning::PublisherRun {
                id: run.id,
                attempt: run.run_attempt,
                workflow: run.workflow_id,
                head,
                event: trigger,
            },
        );
        let ready = tokio::time::timeout(Duration::from_secs(8), completed)
            .await
            .map_err(|_| WEBHOOK_UNAVAILABLE)?
            .map_err(|_| WEBHOOK_UNAVAILABLE)?;
        return Ok(if ready {
            StatusCode::ACCEPTED
        } else {
            StatusCode::NO_CONTENT
        });
    }

    let problems = app.store.db.collection::<Document>("proofProblems");
    let query = doc! {
        "stage": "ready",
        "repository.id": repository_id.to_string()
    };
    let mut matches = problems.find(query).limit(2).await?;
    let Some(problem) = matches.try_next().await? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if matches.try_next().await?.is_some() {
        return Err(BAD_REGISTRY);
    }
    let registration = Registration::read(&problem)?;
    if let Some(Object(installation)) = event.installation.as_ref() {
        if registration.installation_id != installation.id.to_string() {
            return Ok(StatusCode::NO_CONTENT);
        }
    }
    let repository = problem
        .get_document("repository")
        .map_err(|_| BAD_REGISTRY)?;
    let url = problems::repository_url(registered_str(repository, "url")?).ok_or(BAD_REGISTRY)?;
    let attempt = receipt::Attempt {
        registration: &registration,
        slug: url.path().trim_start_matches('/'),
        repository: repository_id,
        run: run.id,
        attempt: run.run_attempt,
    };
    if capture_source {
        return tokio::time::timeout(
            Duration::from_secs(6),
            attempt.capture_source(&app, run.workflow_id),
        )
        .await
        .unwrap_or(Err(ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "workflow_source_capture_timed_out",
        )));
    }
    store_attempt(&app, &attempt, run.workflow_id).await?;
    if app.problem_provisioner.configured() {
        // Leave time to acknowledge a GitHub delivery after saving its identity.
        // A timeout leaves that identity available for redelivery and publisher replay.
        let _ = tokio::time::timeout(
            Duration::from_secs(6),
            process(&app, &attempt, Some(run.workflow_id)),
        )
        .await;
    }
    Ok(StatusCode::ACCEPTED)
}

async fn store_attempt(app: &App, attempt: &receipt::Attempt<'_>, workflow: u64) -> Result<()> {
    let received = DateTime::now();
    let mut snapshot = attempt.inbox_binding();
    snapshot.extend(attempt.registration.pins());
    snapshot.extend(doc! {
        "workflowId": workflow.to_string(),
        "receivedAt": received,
        "expiresAt": DateTime::from_millis(received.timestamp_millis() + INBOX_RETENTION_MS)
    });
    app.store
        .proof_attempts()
        .await?
        .update_one(
            doc! { "_id": attempt.key() },
            doc! { "$setOnInsert": snapshot },
        )
        .upsert(true)
        .await?;
    Ok(())
}

#[derive(Clone, Copy, Serialize)]
struct ReceiptStatus {
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
}

impl ReceiptStatus {
    fn pending(reason: &'static str) -> Self {
        Self {
            status: "unverified",
            reason: Some(reason),
        }
    }
}

async fn process(
    app: &App,
    attempt: &receipt::Attempt<'_>,
    signed_workflow: Option<u64>,
) -> Result<ReceiptStatus> {
    let inbox = app.store.proof_attempts().await?;
    let key = doc! {"_id": attempt.key()};
    let binding = attempt.inbox_binding();
    let check_snapshot = |saved: &Document, workflow: Option<u64>| {
        let pins = attempt.registration.pins();
        let matches_pin = pins
            .iter()
            .all(|(key, value)| saved.get(key) == Some(value))
            || (attempt.registration.historical_pin()
                && pins.keys().all(|key| !saved.contains_key(key)));
        matches_pin
            && binding
                .iter()
                .all(|(field, value)| saved.get(field) == Some(value))
            && workflow.is_none_or(|id| saved.get_str("workflowId").ok() == Some(&id.to_string()))
    };
    if let Some(saved) = inbox.find_one(key.clone()).await? {
        if !check_snapshot(&saved, signed_workflow) {
            return Err(CHANGED);
        }
        if let Ok(status @ ("proved" | "disproved")) = saved.get_str("receiptStatus") {
            return Ok(ReceiptStatus {
                status: if status == "proved" {
                    "proved"
                } else {
                    "disproved"
                },
                reason: None,
            });
        }
    }
    let Some(access) = app
        .problem_provisioner
        .proof_access(&attempt.registration.installation_id, attempt.repository)
        .await
    else {
        return Ok(ReceiptStatus::pending("installation_read_unavailable"));
    };
    let run = match attempt.fetch_run(&access).await {
        Ok(run) => run,
        Err(reason) => return Ok(ReceiptStatus::pending(reason)),
    };
    if signed_workflow.is_some_and(|workflow| workflow != run.workflow_id) {
        return Ok(ReceiptStatus::pending("workflow_id_mismatch"));
    }
    // Publisher replay can recover a missed delivery. Persist only after the
    // installation API supplies the exact successful attempt's identity.
    if signed_workflow.is_none() {
        store_attempt(app, attempt, run.workflow_id).await?;
    }
    let Some(saved) = inbox.find_one(key.clone()).await? else {
        return Ok(ReceiptStatus::pending("inbox_attempt_unavailable"));
    };
    if !check_snapshot(&saved, Some(run.workflow_id)) {
        return Err(CHANGED);
    }
    let result = attempt.verify(&access, &app.http, &run, &saved).await;
    let outcome = match result {
        Ok(mut evidence) => {
            evidence.extend(attempt.registration.pins());
            let proved = evidence.get_str("verdict").ok() == Some("proved");
            if proved {
                app.store
                    .insert_verified_proof(attempt.registration.proof_filter(), evidence)
                    .await?;
            } else if attempt.registration.source_delivered {
                app.store
                    .insert_source_negative_proof(attempt.registration.proof_filter(), evidence)
                    .await?;
            }
            ReceiptStatus {
                status: if proved { "proved" } else { "disproved" },
                reason: None,
            }
        }
        Err(reason) => ReceiptStatus::pending(reason),
    };
    let mut update = key;
    update.insert("receiptStatus", doc! {"$nin": ["proved", "disproved"]});
    let mut status = doc! {"receiptStatus": outcome.status};
    if let Some(reason) = outcome.reason {
        status.insert("receiptReason", reason);
    }
    let mut changes = doc! {"$set": status};
    if outcome.reason.is_none() {
        changes.insert("$unset", doc! {"receiptReason": ""});
    }
    inbox.update_one(update, changes).await?;
    Ok(outcome)
}

fn ready_claim(value: &str) -> Result<Document> {
    let mut filter = problems::problem_identifier_filter(value).ok_or(MISSING)?;
    filter.insert("stage", "ready");
    Ok(filter)
}

async fn replay_attempt(
    State(app): State<App>,
    headers: HeaderMap,
    Path((number, run, attempt)): Path<(String, u64, i64)>,
) -> Result<Json<ReceiptStatus>> {
    auth::publisher(&app, &headers, axum::http::Method::POST).await?;
    if run == 0 || attempt <= 0 {
        return Err(invalid("invalid_proof_attempt"));
    }
    let problem = app
        .store
        .db
        .collection::<Document>("proofProblems")
        .find_one(ready_claim(&number)?)
        .await?
        .ok_or(MISSING)?;
    let registration = Registration::read(&problem)?;
    let repository = problem
        .get_document("repository")
        .map_err(|_| BAD_REGISTRY)?;
    let url = problems::repository_url(registered_str(repository, "url")?).ok_or(BAD_REGISTRY)?;
    let attempt = receipt::Attempt {
        registration: &registration,
        slug: url.path().trim_start_matches('/'),
        repository: registration
            .repository_id
            .parse()
            .map_err(|_| BAD_REGISTRY)?,
        run,
        attempt,
    };
    let status = tokio::time::timeout(Duration::from_secs(35), process(&app, &attempt, None))
        .await
        .unwrap_or_else(|_| Ok(ReceiptStatus::pending("verification_timed_out")))?;
    Ok(Json(status))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProofRecord {
    pub(crate) proof_sha: String,
    run_id: Option<String>,
    run_attempt: Option<i64>,
    run_url: Option<String>,
    pull_request_number: Option<String>,
    author: Option<ProofAuthor>,
    author_retry_at: Option<DateTime>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProofAuthor {
    github_id: String,
    login: String,
}

#[derive(Deserialize)]
struct GithubPull {
    number: u64,
    base: GithubPullBase,
    user: Option<GithubUser>,
}

#[derive(Deserialize)]
struct GithubPullBase {
    repo: GithubId,
}

#[derive(Deserialize)]
struct GithubUser {
    id: u64,
    login: String,
}

async fn pull_author(
    http: &reqwest::Client,
    endpoint: &str,
    repository_id: &str,
    pull_request_number: &str,
) -> Option<ProofAuthor> {
    let pull: GithubPull = http
        .get(endpoint)
        .header("User-Agent", "lean4human")
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()?;
    if pull.base.repo.id.to_string() != repository_id
        || pull.number.to_string() != pull_request_number
    {
        return None;
    }
    let user = pull.user?;
    (user.id > 0 && !user.login.is_empty()).then(|| ProofAuthor {
        github_id: user.id.to_string(),
        login: user.login,
    })
}

async fn refresh_author(
    records: &Collection<ProofRecord>,
    http: &reqwest::Client,
    endpoint: &str,
    registration: &Registration,
    proof: &mut ProofRecord,
    now: DateTime,
) {
    let mut filter = positive_proofs(registration.pinned_proofs());
    filter.extend(doc! {
        "proofSha": &proof.proof_sha,
        "pullRequestNumber": &proof.pull_request_number,
        "author": null
    });
    let mut claim = filter.clone();
    claim.insert(
        "$or",
        [
            doc! {"authorRetryAt": null},
            doc! {"authorRetryAt": {"$lte": now}},
        ],
    );
    let retry_at = DateTime::from_millis(now.timestamp_millis() + AUTHOR_RETRY_MS);
    if !records
        .update_one(claim, doc! {"$set": {"authorRetryAt": retry_at}})
        .await
        .is_ok_and(|update| update.matched_count == 1)
    {
        return;
    }
    let Some(number) = proof.pull_request_number.as_deref() else {
        return;
    };
    if let Some(author) = pull_author(http, endpoint, &registration.repository_id, number).await {
        if let Ok(author_doc) = serialize_to_document(&author) {
            let _ = records
                .update_one(
                    filter,
                    doc! {
                        "$set": {"author": author_doc},
                        "$unset": {"authorRetryAt": ""}
                    },
                )
                .await;
        }
        proof.author = Some(author);
    }
}

#[derive(Deserialize)]
struct HistoryQuery {
    after: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct History {
    status: &'static str,
    proofs: Vec<PublicProof>,
    next_cursor: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PublicProof {
    proof_sha: String,
    proof_url: String,
    run_id: Option<String>,
    run_attempt: Option<i64>,
    run_url: Option<String>,
    pull_request_number: Option<String>,
    pull_request_url: Option<String>,
    author: Option<ProofAuthor>,
}

impl ProofRecord {
    pub(crate) fn run_url(&self, repository_url: &str) -> Option<String> {
        let prefix = format!("{repository_url}/actions/runs/");
        match (self.run_id.as_deref(), self.run_attempt) {
            (Some(id), Some(attempt)) if decimal(id) && attempt > 0 => {
                return Some(format!("{prefix}{id}/attempts/{attempt}"));
            }
            (None, None) => {}
            _ => return None,
        }
        let url = self.run_url.as_deref()?;
        let suffix = url.strip_prefix(&prefix)?;
        let valid = match suffix.split_once("/attempts/") {
            Some((id, attempt)) => decimal(id) && decimal(attempt),
            None => decimal(suffix),
        };
        valid.then(|| url.to_owned())
    }

    fn public(self, repository_url: &str) -> PublicProof {
        let run_url = self.run_url(repository_url);
        PublicProof {
            proof_url: format!("{repository_url}/commit/{}", self.proof_sha),
            run_url,
            pull_request_url: self
                .pull_request_number
                .as_deref()
                .filter(|number| decimal(number))
                .map(|number| format!("{repository_url}/pull/{number}")),
            proof_sha: self.proof_sha,
            run_id: self.run_id,
            run_attempt: self.run_attempt,
            pull_request_number: self.pull_request_number,
            author: self
                .author
                .filter(|author| decimal(&author.github_id) && !author.login.is_empty()),
        }
    }
}

async fn history(
    State(app): State<App>,
    Path(number): Path<String>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<History>> {
    if query.after.as_deref().is_some_and(|value| !sha(value)) {
        return Err(invalid("invalid_proof_cursor"));
    }

    let problems = app.store.db.collection::<Document>("proofProblems");
    let problem = problems
        .find_one(ready_claim(&number)?)
        .await?
        .ok_or(MISSING)?;
    if problem.get_document("repository").is_ok_and(|repository| {
        matches!(
            repository.get("installationId"),
            None | Some(mongodb::bson::Bson::Null)
        )
    }) {
        return Ok(Json(History {
            status: "unproved",
            proofs: Vec::new(),
            next_cursor: None,
        }));
    }
    let registration = Registration::read(&problem)?;
    let repository = problem
        .get_document("repository")
        .map_err(|_| BAD_REGISTRY)?;
    let repository_url =
        problems::repository_url(registered_str(repository, "url")?).ok_or(BAD_REGISTRY)?;
    let records = app.store.proof_records().await?;
    let filter = positive_proofs(registration.pinned_proofs());
    let mut page_filter = filter.clone();
    if let Some(after) = &query.after {
        page_filter.insert("proofSha", doc! {"$gt": after});
    }

    let mut proofs: Vec<ProofRecord> = records
        .find(page_filter)
        .sort(doc! {"proofSha": 1})
        .limit(PAGE_SIZE as i64 + 1)
        .await?
        .try_collect()
        .await?;
    let proved = !proofs.is_empty()
        || (query.after.is_some() && records.find_one(filter.clone()).await?.is_some());
    let next_cursor = if proofs.len() > PAGE_SIZE {
        proofs.truncate(PAGE_SIZE);
        proofs.last().map(|proof| proof.proof_sha.clone())
    } else {
        None
    };

    let now = DateTime::now();
    let slug = repository_url.path().trim_start_matches('/');
    if let Some(proof) = proofs.iter_mut().find(|proof| {
        proof.author.is_none()
            && proof.pull_request_number.as_deref().is_some_and(decimal)
            && proof.author_retry_at.is_none_or(|retry_at| retry_at <= now)
    }) {
        let number = proof.pull_request_number.as_deref().ok_or(BAD_REGISTRY)?;
        let endpoint = format!("https://api.github.com/repos/{slug}/pulls/{number}");
        refresh_author(records, &app.http, &endpoint, &registration, proof, now).await;
    }

    Ok(Json(History {
        status: if proved { "proved" } else { "unproved" },
        proofs: proofs
            .into_iter()
            .map(|proof| proof.public(repository_url.as_str()))
            .collect(),
        next_cursor,
    }))
}

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route(
            "/api/github/webhook",
            post(webhook).layer(DefaultBodyLimit::max(MAX_WORKFLOW_BODY)),
        )
        .route("/api/v1/problems/{number}/proofs", get(history))
        .route(
            "/api/v1/admin/problems/{number}/proof-attempts/{run}/{attempt}/replay",
            post(replay_attempt),
        )
}

#[cfg(test)]
#[path = "../tests/proofs.rs"]
mod tests;
