use super::*;
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query},
};
use futures_util::TryStreamExt;
use mongodb::bson::{doc, serialize_to_document, DateTime, Document};
use mongodb::Collection;
use ring::hmac;
use serde::{Deserialize, Serialize};

const INBOX_RETENTION_MS: i64 = 90 * 24 * 60 * 60 * 1_000;
const AUTHOR_RETRY_MS: i64 = 15 * 60 * 1_000;
const PAGE_SIZE: usize = 50;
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
    installation: Option<GithubId>,
    repository: GithubId,
    workflow_run: WorkflowRun,
}

#[derive(Deserialize)]
struct WorkflowRun {
    id: u64,
    run_attempt: i64,
    workflow_id: u64,
    repository: GithubId,
    status: String,
    conclusion: Option<String>,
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
        doc! {
            "installationId": &self.installation_id,
            "repositoryId": &self.repository_id,
            "targetId": &self.target_id,
            "targetDigest": &self.target_digest,
            "baselineSha": &self.baseline_sha
        }
    }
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

fn sha(value: &str) -> bool {
    value.len() == 40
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
    let key = app.github_webhook_key.as_ref().ok_or(WEBHOOK_UNAVAILABLE)?;
    verify_signature(key, &headers, &body)?;

    if headers.get("x-github-event").and_then(|v| v.to_str().ok()) != Some("workflow_run") {
        return Ok(StatusCode::NO_CONTENT);
    }

    let event: WorkflowEvent =
        serde_json::from_slice(&body).map_err(|_| invalid("invalid_github_workflow_event"))?;
    let run = event.workflow_run;
    if event.action != "completed"
        || run.status != "completed"
        || run.conclusion.as_deref() != Some("success")
    {
        return Ok(StatusCode::NO_CONTENT);
    }
    let Some(installation) = event.installation else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if installation.id == 0
        || run.id == 0
        || run.run_attempt <= 0
        || run.workflow_id == 0
        || event.repository.id == 0
        || run.repository.id != event.repository.id
    {
        return Err(invalid("invalid_github_workflow_identity"));
    }

    let problems = app.store.db.collection::<Document>("proofProblems");
    let mut matches = problems
        .find(doc! {
            "stage": "ready",
            "repository.id": event.repository.id.to_string(),
            "repository.installationId": installation.id.to_string()
        })
        .limit(2)
        .await?;
    let Some(problem) = matches.try_next().await? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if matches.try_next().await?.is_some() {
        return Err(BAD_REGISTRY);
    }
    let registration = Registration::read(&problem)?;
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
    proof_sha: String,
    run_id: String,
    run_attempt: i64,
    pull_request_number: String,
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
    let mut filter = registration.proof_filter();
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
    if let Some(author) = pull_author(
        http,
        endpoint,
        &registration.repository_id,
        &proof.pull_request_number,
    )
    .await
    {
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

fn repository_slug(repository: &Document) -> Result<String> {
    let url = url::Url::parse(registered_str(repository, "url")?).map_err(|_| BAD_REGISTRY)?;
    let slug = url
        .path()
        .trim_end_matches('/')
        .strip_prefix('/')
        .ok_or(BAD_REGISTRY)?;
    let (owner, name) = slug.split_once('/').ok_or(BAD_REGISTRY)?;
    let segment = |value: &str| {
        !value.is_empty()
            && value != "."
            && value != ".."
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    if url.host_str() != Some("github.com")
        || url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !segment(owner)
        || !segment(name)
    {
        return Err(BAD_REGISTRY);
    }
    Ok(slug.to_owned())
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
    run_id: String,
    run_attempt: i64,
    run_url: String,
    pull_request_number: String,
    pull_request_url: String,
    author: Option<ProofAuthor>,
}

impl ProofRecord {
    fn validate(&self) -> Result<()> {
        if !sha(&self.proof_sha)
            || !decimal(&self.run_id)
            || self.run_attempt <= 0
            || !decimal(&self.pull_request_number)
            || self
                .author
                .as_ref()
                .is_some_and(|author| !decimal(&author.github_id) || author.login.is_empty())
        {
            return Err(BAD_REGISTRY);
        }
        Ok(())
    }

    fn public(self, repository_url: &str) -> PublicProof {
        PublicProof {
            proof_url: format!("{repository_url}/commit/{}", self.proof_sha),
            run_url: format!(
                "{repository_url}/actions/runs/{}/attempts/{}",
                self.run_id, self.run_attempt
            ),
            pull_request_url: format!("{repository_url}/pull/{}", self.pull_request_number),
            proof_sha: self.proof_sha,
            run_id: self.run_id,
            run_attempt: self.run_attempt,
            pull_request_number: self.pull_request_number,
            author: self.author,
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
    let registration = Registration::read(&problem)?;
    let slug = repository_slug(
        problem
            .get_document("repository")
            .map_err(|_| BAD_REGISTRY)?,
    )?;
    let records = app.store.proof_records().await?;
    let filter = registration.proof_filter();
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

    for proof in &proofs {
        proof.validate()?;
    }
    let now = DateTime::now();
    if let Some(proof) = proofs.iter_mut().find(|proof| {
        proof.author.is_none() && proof.author_retry_at.is_none_or(|retry_at| retry_at <= now)
    }) {
        let endpoint = format!(
            "https://api.github.com/repos/{slug}/pulls/{}",
            proof.pull_request_number
        );
        refresh_author(records, &app.http, &endpoint, &registration, proof, now).await;
    }

    let repository_url = format!("https://github.com/{slug}");
    Ok(Json(History {
        status: if proved { "proved" } else { "unproved" },
        proofs: proofs
            .into_iter()
            .map(|proof| proof.public(&repository_url))
            .collect(),
        next_cursor,
    }))
}

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route(
            "/api/github/webhook",
            post(webhook).layer(DefaultBodyLimit::max(25 * 1024 * 1024)),
        )
        .route("/api/v1/problems/{number}/proofs", get(history))
}

#[cfg(test)]
#[path = "../tests/proofs.rs"]
mod tests;
