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

fn parse_workflow_event(body: &[u8]) -> Result<WorkflowEvent> {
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
    number: i64,
    installation_id: String,
    repository_id: String,
    target_id: String,
    target_digest: String,
    baseline_sha: String,
}

impl Registration {
    fn read(problem: &Document) -> Result<Self> {
        let repository = problem
            .get_document("repository")
            .map_err(|_| BAD_REGISTRY)?;
        let target = problem.get_document("target").map_err(|_| BAD_REGISTRY)?;
        let number = problem.get_i64("number").map_err(|_| BAD_REGISTRY)?;
        let baseline_sha = registered_str(target, "baselineSha")?;
        if number <= 0 || !sha(baseline_sha) {
            return Err(BAD_REGISTRY);
        }

        Ok(Self {
            number,
            installation_id: stored_id(repository, "installationId")?,
            repository_id: stored_id(repository, "id")?,
            target_id: registered_str(target, "id")?.to_owned(),
            target_digest: registered_str(target, "digest")?.to_owned(),
            baseline_sha: baseline_sha.to_owned(),
        })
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
    let equality = proof_binding(
        "$$installation",
        "$$repo",
        "$$target",
        "$$digest",
        "$$baseline",
    )
    .into_iter()
    .map(|(field, binding)| doc! {"$eq": [format!("${field}"), binding]})
    .collect::<Vec<_>>();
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

    if headers.get("x-github-event").and_then(|v| v.to_str().ok()) != Some("workflow_run") {
        return Ok(StatusCode::NO_CONTENT);
    }

    let event = parse_workflow_event(&body)?;
    let Object(run) = event.workflow_run;
    let repository_id = event.repository.0.id;
    if event.action != "completed"
        || run.status != "completed"
        || run.conclusion.as_deref() != Some("success")
    {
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
    let key = format!(
        "{}:{}:{}:{}",
        registration.installation_id, registration.repository_id, run.id, run.run_attempt
    );
    let received = DateTime::now();
    let mut snapshot = registration.proof_filter();
    snapshot.extend(doc! {
        "problemNumber": registration.number,
        "runId": run.id.to_string(),
        "runAttempt": run.run_attempt,
        "workflowId": run.workflow_id.to_string(),
        "receivedAt": received,
        "expiresAt": DateTime::from_millis(received.timestamp_millis() + INBOX_RETENTION_MS)
    });
    app.store
        .proof_attempts()
        .await?
        .update_one(doc! { "_id": &key }, doc! { "$setOnInsert": snapshot })
        .upsert(true)
        .await?;

    Ok(StatusCode::ACCEPTED)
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
    let mut filter = positive_proofs(registration.proof_filter());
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
    Path(number): Path<i64>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<History>> {
    if number <= 0 {
        return Err(MISSING);
    }
    if query.after.as_deref().is_some_and(|value| !sha(value)) {
        return Err(invalid("invalid_proof_cursor"));
    }

    let problems = app.store.db.collection::<Document>("proofProblems");
    let problem = problems
        .find_one(doc! {"number": number, "stage": "ready"})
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
    let filter = positive_proofs(registration.proof_filter());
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
}

#[cfg(test)]
#[path = "../tests/proofs.rs"]
mod tests;
