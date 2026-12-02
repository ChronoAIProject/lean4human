use super::*;
use crate::provisioning::ProofAccess;
use reqwest::{Method, RequestBuilder};
use ring::digest::{digest, SHA256};
use serde::de::DeserializeOwned;
use std::{
    collections::BTreeMap,
    io::{Cursor, Read},
};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

const SOURCE: &str = "the-omega-institute/lean4human-prover-template";
const ORGANIZATION_SOURCE: &str = "lean4human/lean4human-proof-policy";
const PATH: &str = ".github/workflows/paper-proof-decision.yml";
const REVISION: &str = "6df31967dfebf20d8e49712febbe92b029928e78";
pub(super) const ACCEPTED_REVISIONS: [&str; 2] =
    [REVISION, "f5b1fd587d89d5092e2698ada59e0aab38637fac"];
pub(super) const CHECKER: &str = "55048672a6a06975ea8b588e2d4e93f374581cda";
const SCHEMA: &str = "mathesis.paper-contribution.v1";
const MAX_ARCHIVE: usize = 8 * 1024 * 1024;
const MAX_JSON: usize = 4 * 1024 * 1024;
const MAX_LOG: usize = 8 * 1024 * 1024;
const SOURCE_QUERY: &str = r#"
query($suite:ID!) {
  node(id:$suite) {
    ... on CheckSuite {
      id app { databaseId }
      commit { oid repository { databaseId nameWithOwner } }
      workflowRun {
        id databaseId runAttempt event
        workflow { databaseId resourcePath }
        file { path repositoryName repositoryFileUrl }
      }
    }
  }
}
"#;

pub(super) type Verification<T> = std::result::Result<T, &'static str>;

pub(super) fn retryable(reason: &str) -> bool {
    matches!(
        reason,
        "installation_read_temporarily_unavailable"
            | "github_temporarily_unavailable"
            | "workflow_source_pending"
            | "artifact_upload_pending"
            | "artifact_unavailable"
    )
}

pub(super) fn temporary_status(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::REQUEST_TIMEOUT
            | StatusCode::TOO_MANY_REQUESTS
            | StatusCode::INTERNAL_SERVER_ERROR
            | StatusCode::BAD_GATEWAY
            | StatusCode::SERVICE_UNAVAILABLE
            | StatusCode::GATEWAY_TIMEOUT
    )
}

pub(super) fn is_proof_workflow(path: Option<&str>, event: Option<&str>) -> bool {
    path == Some(PATH) && event == Some("pull_request")
}

pub(super) fn can_be_proof_workflow(path: Option<&str>, event: Option<&str>) -> bool {
    matches!(path, None | Some(PATH)) && matches!(event, None | Some("pull_request"))
}

#[derive(Deserialize)]
pub(super) struct Run {
    pub workflow_id: u64,
    id: u64,
    run_attempt: i64,
    node_id: String,
    check_suite_node_id: String,
    repository: RunRepo,
    head_repository: GithubId,
    head_branch: Option<String>,
    head_sha: String,
    path: String,
    event: String,
    status: String,
    conclusion: Option<String>,
    pull_requests: Vec<RunPull>,
}

#[derive(Deserialize)]
struct RunRepo {
    id: u64,
    full_name: String,
}

#[derive(Deserialize)]
struct RunPull {
    id: u64,
    number: u64,
    base: PullRef,
    head: PullRef,
}

#[derive(Deserialize)]
struct PullRef {
    repo: GithubId,
    sha: String,
    #[serde(rename = "ref")]
    branch: String,
}

#[derive(Deserialize)]
struct CanonicalPull {
    #[serde(flatten)]
    pull: RunPull,
    user: GithubId,
}

pub(super) struct Attempt<'a> {
    pub registration: &'a Registration,
    pub slug: &'a str,
    pub repository: u64,
    pub run: u64,
    pub attempt: i64,
}

impl Attempt<'_> {
    pub fn key(&self) -> String {
        format!(
            "{}:{}:{}:{}",
            self.registration.installation_id, self.repository, self.run, self.attempt
        )
    }

    pub fn inbox_binding(&self) -> Document {
        let mut binding = self.registration.proof_filter();
        binding.insert("problemId", &self.registration.problem_id);
        binding.extend(doc! {
            "runId": self.run.to_string(),
            "runAttempt": self.attempt,
        });
        binding
    }

    pub async fn fetch_run(&self, access: &ProofAccess<'_>) -> Verification<Run> {
        let run = self
            .fetch(access, &format!("/attempts/{}", self.attempt))
            .await?;
        if run.status != "completed" || run.conclusion.as_deref() != Some("success") {
            return Err("run_not_successful");
        }
        Ok(run)
    }

    async fn fetch(&self, access: &ProofAccess<'_>, suffix: &str) -> Verification<Run> {
        let run: Run = json(access.request(
            Method::GET,
            &format!("repos/{}/actions/runs/{}{suffix}", self.slug, self.run),
        ))
        .await?;
        if run.id != self.run
            || run.run_attempt != self.attempt
            || run.repository.id != self.repository
            || run.repository.full_name != self.slug
            || run.workflow_id == 0
        {
            return Err("run_identity_mismatch");
        }
        Ok(run)
    }

    pub async fn capture_source(&self, app: &App, signed_workflow: u64) -> Result<StatusCode> {
        let Ok(access) = app
            .problem_provisioner
            .proof_access(&self.registration.installation_id, self.repository)
            .await
        else {
            return Ok(StatusCode::NO_CONTENT);
        };
        // The unsuffixed REST endpoint and GraphQL must both see the signed
        // attempt as current. A stale in-progress delivery cannot seed replay.
        let Ok(run) = self.fetch(&access, "").await else {
            return Ok(StatusCode::NO_CONTENT);
        };
        if run.workflow_id != signed_workflow
            || !is_proof_workflow(Some(&run.path), Some(&run.event))
            || !matches!(run.status.as_str(), "in_progress" | "completed")
            || !sha(&run.head_sha)
        {
            return Ok(StatusCode::NO_CONTENT);
        }
        let Ok(suite) = fetch_source(&access, &run).await else {
            return Ok(StatusCode::NO_CONTENT);
        };
        if self.check_source(&run, &suite).is_err() {
            return Ok(StatusCode::NO_CONTENT);
        }
        let source = serialize_to_document(&suite).map_err(|_| BAD_REGISTRY)?;
        store_attempt(app, self, signed_workflow, false).await?;
        let mut filter = self.inbox_binding();
        filter.extend(doc! {
            "_id": self.key(),
            "workflowId": signed_workflow.to_string(),
            "expiresAt": {"$gt": DateTime::now()},
            "$or": [
                {"workflowSource": {"$exists": false}},
                {"workflowSource": &source},
            ],
        });
        let saved = app
            .store
            .proof_attempts()
            .await?
            .update_one(filter, doc! { "$set": {"workflowSource": source} })
            .await?;
        Ok(if saved.matched_count == 1 {
            StatusCode::ACCEPTED
        } else {
            StatusCode::NO_CONTENT
        })
    }

    pub async fn verify(
        &self,
        access: &ProofAccess<'_>,
        http: &reqwest::Client,
        run: &Run,
        saved: &Document,
    ) -> Verification<(Document, Vec<u8>)> {
        if !is_proof_workflow(Some(&run.path), Some(&run.event)) {
            return Err("independent_workflow_unavailable");
        }
        let suite = fetch_source(access, run).await?;
        let workflow = self.check_source_identity(run, &suite)?;
        if workflow.run_attempt == self.attempt && workflow.file.is_none() {
            return Err("workflow_source_pending");
        }
        if workflow.run_attempt > self.attempt {
            if saved
                .get_datetime("expiresAt")
                .ok()
                .is_none_or(|expires| *expires <= DateTime::now())
            {
                return Err("workflow_source_unavailable");
            }
            let captured = saved
                .get_document("workflowSource")
                .map_err(|_| "workflow_source_unavailable")?;
            let captured: Suite = mongodb::bson::deserialize_from_document(captured.clone())
                .map_err(|_| "workflow_source_mismatch")?;
            self.check_source(run, &captured)?;
        } else {
            self.check_source(run, &suite)?;
        }
        let pull = self.check_pull(run)?;
        let (upload, artifacts, registry) = tokio::try_join!(
            self.upload_step(access, run),
            self.artifacts(access),
            json::<Registry>(
                access
                    .raw(&format!("repos/{}/contents/lean/targets.json", self.slug))
                    .query(&[("ref", self.registration.baseline_sha.as_str())])
            )
        )?;
        let artifact = artifacts.original(self, run, &upload)?;
        let bytes = download(access, http, self.slug, artifact).await?;
        let (evidence, verdict) = check_archive(self, run, pull, registry, &bytes)?;
        let number = evidence.identity.pull_request;
        artifacts.check_name(artifact, number, self.attempt)?;
        if pull.is_none() {
            let canonical =
                json(access.request(Method::GET, &format!("repos/{}/pulls/{number}", self.slug)))
                    .await?;
            self.check_canonical_pull(run, &evidence.identity, &canonical)?;
        }
        Ok((
            doc! {
                "verdict": verdict.as_str(),
                "proofSha": &run.head_sha,
                "runId": self.run.to_string(),
                "runAttempt": self.attempt,
                "pullRequestNumber": number.to_string(),
                "author": {"githubId": evidence.identity.contributor_id.to_string(), "login": evidence.identity.contributor},
                "receiptEvidence": {
                    "workflowRevision": REVISION,
                    "checkerRevision": CHECKER,
                    "checkSuiteNodeId": &run.check_suite_node_id,
                    "artifactId": artifact.id.to_string(),
                    "artifactDigest": artifact.digest.as_deref(),
                    "inputDigest": evidence.input_digest,
                    "kernelLogSha256": evidence.comparison.report_digest,
                }
            },
            bytes,
        ))
    }

    fn check_source_identity<'a>(
        &self,
        run: &Run,
        suite: &'a Suite,
    ) -> Verification<&'a SourceRun> {
        let workflow = suite
            .workflow_run
            .as_ref()
            .ok_or("workflow_source_unavailable")?;
        if suite.id != run.check_suite_node_id
            || suite
                .app
                .as_ref()
                .is_none_or(|app| app.database_id != 15368)
            || suite.commit.oid != run.head_sha
            || suite.commit.repository.database_id != self.repository
            || suite.commit.repository.name_with_owner != self.slug
            || workflow.id != run.node_id
            || workflow.database_id != self.run
            || workflow.event != run.event
            || workflow.workflow.database_id != run.workflow_id
        {
            return Err("workflow_source_mismatch");
        }
        Ok(workflow)
    }

    fn check_source(&self, run: &Run, suite: &Suite) -> Verification<()> {
        let workflow = self.check_source_identity(run, suite)?;
        let file = workflow
            .file
            .as_ref()
            .ok_or("workflow_source_unavailable")?;
        let source = file.repository_name.as_str();
        if !matches!(source, SOURCE | ORGANIZATION_SOURCE) {
            return Err("workflow_source_mismatch");
        }
        let source_url = format!("https://github.com/{source}/blob/{REVISION}/{PATH}");
        let required_path = format!("/{}/actions/workflows/required/{source}/{PATH}", self.slug);
        if workflow.run_attempt != self.attempt
            || workflow.workflow.resource_path != required_path
            || file.path != PATH
            || file.repository_file_url != source_url
        {
            return Err("workflow_source_mismatch");
        }
        Ok(())
    }

    fn check_pull<'a>(&self, run: &'a Run) -> Verification<Option<&'a RunPull>> {
        if run.head_repository.id == 0 || !sha(&run.head_sha) {
            return Err("original_pull_request_mismatch");
        }
        let pull = match run.pull_requests.as_slice() {
            [] => return Ok(None),
            [pull] => pull,
            _ => return Err("original_pull_request_unavailable"),
        };
        if pull.id == 0
            || pull.number == 0
            || pull.base.repo.id != self.repository
            || pull.head.repo.id != run.head_repository.id
            || pull.base.branch != "main"
            || pull.base.sha != self.registration.baseline_sha
            || pull.head.sha != run.head_sha
            || run
                .head_branch
                .as_ref()
                .is_some_and(|branch| *branch != pull.head.branch)
        {
            return Err("original_pull_request_mismatch");
        }
        Ok(Some(pull))
    }

    fn check_canonical_pull(
        &self,
        run: &Run,
        original: &Identity,
        canonical: &CanonicalPull,
    ) -> Verification<()> {
        let pull = &canonical.pull;
        // The pinned workflow binds the original commits. This lookup still
        // works after the PR closes, either branch advances, or the author changes login.
        if pull.id == 0
            || pull.number != original.pull_request
            || pull.base.repo.id != self.repository
            || pull.base.branch != "main"
            || pull.head.repo.id != run.head_repository.id
            || pull.head.branch.is_empty()
            || run.head_branch.as_deref() != Some(pull.head.branch.as_str())
            || canonical.user.id != original.contributor_id
        {
            return Err("canonical_pull_request_mismatch");
        }
        Ok(())
    }

    async fn upload_step(&self, access: &ProofAccess<'_>, run: &Run) -> Verification<UploadWindow> {
        let jobs: Jobs = json(access.request(
            Method::GET,
            &format!(
                "repos/{}/actions/runs/{}/attempts/{}/jobs",
                self.slug, self.run, self.attempt
            ),
        ))
        .await?;
        let [job] = jobs.jobs.as_slice() else {
            return Err("artifact_upload_unavailable");
        };
        if jobs.total_count != 1
            || job.run_id != self.run
            || job.run_attempt != self.attempt
            || job.head_sha != run.head_sha
            || job.conclusion.as_deref() != Some("success")
        {
            return Err("artifact_upload_unavailable");
        }
        let mut steps = job.steps.iter().filter(|step| step.number == 10);
        let step = steps.next().ok_or("artifact_upload_unavailable")?;
        if steps.next().is_some()
            || step.name != "Run actions/upload-artifact@ea165f8d65b6e75b540449e92b4886f43607fa02"
        {
            return Err("artifact_upload_unavailable");
        }
        match step.conclusion.as_deref() {
            Some("success") => {}
            None => return Err("artifact_upload_pending"),
            Some(_) => return Err("artifact_upload_unavailable"),
        }
        let started = stamp(step.started_at.as_deref()).ok_or("artifact_upload_unavailable")?;
        let completed = stamp(step.completed_at.as_deref()).ok_or("artifact_upload_unavailable")?;
        Ok(UploadWindow { started, completed })
    }

    async fn artifacts(&self, access: &ProofAccess<'_>) -> Verification<Artifacts> {
        let result: Artifacts = json(access.request(
            Method::GET,
            &format!(
                "repos/{}/actions/runs/{}/artifacts?per_page=100",
                self.slug, self.run
            ),
        ))
        .await?;
        if result.total_count != result.artifacts.len() {
            return Err("artifact_list_incomplete");
        }
        Ok(result)
    }
}

async fn fetch_source(access: &ProofAccess<'_>, run: &Run) -> Verification<Suite> {
    let source = access.request(Method::POST, "graphql").json(&json!({
        "query": SOURCE_QUERY,
        "variables": {"suite": run.check_suite_node_id}
    }));
    let result: Graphql<SourceData> = json(source).await?;
    if !result.errors.is_empty() {
        return Err("workflow_source_unavailable");
    }
    result
        .data
        .and_then(|data| data.node)
        .ok_or("workflow_source_pending")
}

#[derive(Deserialize)]
struct Graphql<T> {
    data: Option<T>,
    #[serde(default)]
    errors: Vec<Value>,
}
#[derive(Deserialize)]
struct SourceData {
    node: Option<Suite>,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Suite {
    id: String,
    app: Option<DatabaseId>,
    commit: SourceCommit,
    workflow_run: Option<SourceRun>,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct DatabaseId {
    database_id: u64,
}
#[derive(Deserialize, Serialize)]
struct SourceCommit {
    oid: String,
    repository: SourceRepo,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceRepo {
    database_id: u64,
    name_with_owner: String,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceRun {
    id: String,
    database_id: u64,
    run_attempt: i64,
    event: String,
    workflow: Workflow,
    file: Option<SourceFile>,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Workflow {
    database_id: u64,
    resource_path: String,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceFile {
    path: String,
    repository_name: String,
    repository_file_url: String,
}

#[derive(Deserialize)]
struct Jobs {
    total_count: usize,
    jobs: Vec<Job>,
}
#[derive(Deserialize)]
struct Job {
    run_id: u64,
    run_attempt: i64,
    head_sha: String,
    conclusion: Option<String>,
    steps: Vec<Step>,
}
#[derive(Deserialize)]
struct Step {
    number: u64,
    name: String,
    conclusion: Option<String>,
    started_at: Option<String>,
    completed_at: Option<String>,
}
struct UploadWindow {
    started: OffsetDateTime,
    completed: OffsetDateTime,
}

#[derive(Deserialize)]
struct Artifacts {
    total_count: usize,
    artifacts: Vec<Artifact>,
}
#[derive(Deserialize)]
struct Artifact {
    id: u64,
    name: String,
    digest: Option<String>,
    size_in_bytes: usize,
    expired: bool,
    created_at: String,
    workflow_run: Option<ArtifactRun>,
}
#[derive(Deserialize)]
struct ArtifactRun {
    id: u64,
    repository_id: u64,
    head_repository_id: u64,
    head_sha: String,
}

impl Artifacts {
    fn original(
        &self,
        attempt: &Attempt<'_>,
        run: &Run,
        upload: &UploadWindow,
    ) -> Verification<&Artifact> {
        if self.artifacts.is_empty() {
            return Err("artifact_unavailable");
        }
        let mut matches = self
            .artifacts
            .iter()
            .filter(|item| item.matches(attempt, run, upload));
        let artifact = matches.next().ok_or("artifact_binding_mismatch")?;
        if matches.next().is_some() {
            return Err("artifact_binding_mismatch");
        }
        Ok(artifact)
    }

    fn check_name(&self, artifact: &Artifact, number: u64, attempt: i64) -> Verification<()> {
        let expected = format!("mathesis-proof-decision-{number}-{attempt}");
        if artifact.name != expected
            || self
                .artifacts
                .iter()
                .filter(|item| item.name == expected)
                .count()
                != 1
        {
            return Err("artifact_binding_mismatch");
        }
        Ok(())
    }
}

impl Artifact {
    fn matches(&self, attempt: &Attempt<'_>, run: &Run, upload: &UploadWindow) -> bool {
        self.id != 0
            && !self.expired
            && (1..=MAX_ARCHIVE).contains(&self.size_in_bytes)
            && self
                .digest
                .as_deref()
                .and_then(|value| value.strip_prefix("sha256:"))
                .is_some_and(sha256)
            && stamp(Some(&self.created_at))
                .is_some_and(|at| upload.started <= at && at <= upload.completed)
            && self.workflow_run.as_ref().is_some_and(|bound| {
                bound.id == attempt.run
                    && bound.repository_id == attempt.repository
                    && bound.head_repository_id == run.head_repository.id
                    && bound.head_sha == run.head_sha
            })
    }
}

fn stamp(value: Option<&str>) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(value?, &Rfc3339).ok()
}

async fn json<T: DeserializeOwned>(request: RequestBuilder) -> Verification<T> {
    let response = request
        .send()
        .await
        .map_err(|error| read_error(error, "github_unavailable"))?;
    if response.status() != StatusCode::OK {
        return Err(read_status(response.status(), "github_unavailable"));
    }
    let bytes = bounded(response, MAX_JSON).await?;
    serde_json::from_slice(&bytes).map_err(|_| "invalid_github_response")
}

fn read_error(error: reqwest::Error, reason: &'static str) -> &'static str {
    if error.is_timeout() || error.is_connect() || error.is_request() {
        "github_temporarily_unavailable"
    } else {
        reason
    }
}

fn read_status(status: StatusCode, reason: &'static str) -> &'static str {
    if temporary_status(status) {
        "github_temporarily_unavailable"
    } else {
        reason
    }
}

async fn bounded(mut response: reqwest::Response, limit: usize) -> Verification<Vec<u8>> {
    if response.content_length().is_some_and(|n| n > limit as u64) {
        return Err("github_response_too_large");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "github_temporarily_unavailable")?
    {
        if chunk.len() > limit - bytes.len() {
            return Err("github_response_too_large");
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn download(
    access: &ProofAccess<'_>,
    http: &reqwest::Client,
    slug: &str,
    artifact: &Artifact,
) -> Verification<Vec<u8>> {
    let response = access
        .request(
            Method::GET,
            &format!("repos/{slug}/actions/artifacts/{}/zip", artifact.id),
        )
        .send()
        .await
        .map_err(|error| read_error(error, "artifact_download_failed"))?;
    if response.status() != StatusCode::FOUND {
        return Err(read_status(response.status(), "artifact_download_failed"));
    }
    let url = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|value| url::Url::parse(value.to_str().ok()?).ok())
        .filter(|url| {
            #[cfg(test)]
            if access.is_test_origin(url) {
                return true;
            }
            download_host(url)
        })
        .ok_or("artifact_download_origin_mismatch")?;
    // The artifact redirect is signed by GitHub. The storage request carries no App token.
    let response = http
        .get(url)
        .send()
        .await
        .map_err(|error| read_error(error, "artifact_download_failed"))?;
    if response.status() != StatusCode::OK {
        return Err(read_status(response.status(), "artifact_download_failed"));
    }
    let bytes = bounded(response, MAX_ARCHIVE).await?;
    if bytes.len() != artifact.size_in_bytes
        || artifact.digest.as_deref() != Some(&format!("sha256:{}", hash(&bytes)))
    {
        return Err("artifact_digest_mismatch");
    }
    Ok(bytes)
}

fn download_host(url: &url::Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && url.domain().is_some_and(|host| {
            host.ends_with(".blob.core.windows.net")
                || host.ends_with(".actions.githubusercontent.com")
        })
}

#[derive(Deserialize)]
struct Registry {
    schema: String,
    repository: String,
    branch: String,
    harness_revision: String,
    environment: Value,
    targets: BTreeMap<String, Target>,
}
#[derive(Deserialize)]
struct Plan {
    schema: String,
    identity: Identity,
    branch: String,
    maintenance: bool,
    shards: Vec<Shard>,
}
#[derive(Deserialize, PartialEq)]
struct Identity {
    repository: String,
    pull_request: u64,
    contributor: String,
    contributor_id: u64,
    base: String,
    head: String,
    harness_revision: String,
}
#[derive(Deserialize)]
struct Shard {
    id: String,
    target: Target,
    environment: Value,
    environment_files: BTreeMap<String, String>,
    input_digest: String,
    verification: VerificationInput,
}
#[derive(Deserialize, PartialEq)]
struct Target {
    kind: String,
    state: String,
    target_digest: String,
    source: Value,
}
#[derive(Deserialize)]
struct VerificationInput {
    target_digest: String,
    toolchain: String,
}
#[derive(Deserialize)]
struct Receipt {
    schema: String,
    identity: Identity,
    target: String,
    kind: String,
    source: Value,
    input_digest: String,
    receipt: Verdict,
    comparison: Comparison,
}
#[derive(Deserialize)]
struct Verdict {
    verdict: String,
    target_digest: String,
    solution_digest: String,
    toolchain: String,
}
#[derive(Deserialize)]
struct Comparison {
    backend: String,
    sandboxed: bool,
    lean_kernel: bool,
    nanoda: bool,
    target_digest: String,
    solution_digest: String,
    toolchain: String,
    report_digest: String,
}

pub(super) fn hash(bytes: &[u8]) -> String {
    digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn sha256(value: &str) -> bool {
    value.len() == 64 && sha(value)
}

fn check_archive(
    attempt: &Attempt<'_>,
    run: &Run,
    pull: Option<&RunPull>,
    registry: Registry,
    bytes: &[u8],
) -> Verification<(Receipt, ProofVerdict)> {
    let invalid = "invalid_original_artifact";
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid)?;
    if zip.len() != 3 || zip.has_overlapping_files().map_err(|_| invalid)? {
        return Err(invalid);
    }
    let plan: Plan =
        serde_json::from_slice(&entry(&mut zip, "plan.json", MAX_JSON)?).map_err(|_| invalid)?;
    let receipt: Receipt =
        serde_json::from_slice(&entry(&mut zip, "proof-output/receipt.json", MAX_JSON)?)
            .map_err(|_| invalid)?;
    let log = entry(&mut zip, "proof-output/kernel.log", MAX_LOG)?;
    let [shard] = plan.shards.as_slice() else {
        return Err("target_binding_mismatch");
    };
    let registered = attempt.registration;
    if registry.schema != "mathesis.paper-targets.v1"
        || registry.repository != attempt.slug
        || registry.branch != "main"
        || registry.harness_revision != CHECKER
        || registry.targets.len() != 1
        || registry.targets.get(&registered.target_id) != Some(&shard.target)
        || plan.schema != SCHEMA
        || plan.branch != "main"
        || plan.maintenance
        || shard.id != registered.target_id
        || shard.target.target_digest != registered.target_digest
        || !matches!(
            shard.target.kind.as_str(),
            "open-question" | "written-result"
        )
        || shard.target.state != "ready"
        || !sha256(&shard.target.target_digest)
        || shard.verification.target_digest != registered.target_digest
        || !registry.environment.is_object()
        || registry.environment != shard.environment
        || shard.environment_files.is_empty()
        || !shard.environment_files.values().all(|value| sha256(value))
        || !sha256(&shard.input_digest)
    {
        return Err("target_binding_mismatch");
    }
    let identity = &plan.identity;
    if identity.repository != attempt.slug
        || identity.pull_request == 0
        || pull.is_some_and(|pull| identity.pull_request != pull.number)
        || identity.base != registered.baseline_sha
        || identity.head != run.head_sha
        || identity.harness_revision != CHECKER
        || identity.contributor_id == 0
        || identity.contributor.is_empty()
        || receipt.identity != *identity
    {
        return Err("receipt_identity_mismatch");
    }
    let verdict = &receipt.receipt;
    let comparison = &receipt.comparison;
    if receipt.schema != SCHEMA
        || receipt.target != shard.id
        || receipt.kind != shard.target.kind
        || receipt.source != shard.target.source
        || receipt.input_digest != shard.input_digest
        || verdict.target_digest != registered.target_digest
        || comparison.target_digest != registered.target_digest
        || !sha256(&verdict.solution_digest)
        || comparison.solution_digest != verdict.solution_digest
        || verdict.toolchain.is_empty()
        || verdict.toolchain != shard.verification.toolchain
        || comparison.toolchain != verdict.toolchain
        || comparison.backend != "lean-lake-comparator.v1"
        || !comparison.sandboxed
        || !comparison.lean_kernel
        || !comparison.nanoda
        || comparison.report_digest != hash(&log)
    {
        return Err("receipt_evidence_mismatch");
    }
    // Mathesis aggregates a written result's disproof as source-conflict.
    // The verified raw receipt carries the mathematical verdict for the fixed proposition.
    let verdict = ProofVerdict::parse(&verdict.verdict).ok_or("unknown_receipt_verdict")?;
    Ok((receipt, verdict))
}

fn entry(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    name: &str,
    limit: usize,
) -> Verification<Vec<u8>> {
    let invalid = "invalid_original_artifact";
    let file = zip.by_name(name).map_err(|_| invalid)?;
    if !file.is_file() || file.is_symlink() || file.size() == 0 || file.size() > limit as u64 {
        return Err(invalid);
    }
    let size = file.size() as usize;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid)?;
    if bytes.len() != size {
        return Err(invalid);
    }
    Ok(bytes)
}

#[cfg(test)]
#[path = "../../tests/proof_receipts.rs"]
mod tests;

#[cfg(test)]
mod kind_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn raw_receipt_decides_the_same_baseline_target_for_both_kinds() {
        for kind in ["open-question", "written-result"] {
            for verdict in ["proved", "disproved"] {
                assert_eq!(
                    verify_kind(kind, kind, kind, verdict),
                    Ok(verdict.to_owned()),
                    "{kind} {verdict}"
                );
            }
        }
    }

    #[test]
    fn rejects_mismatched_kinds_and_nonmathematical_outcomes() {
        assert_eq!(
            verify_kind(
                "open-question",
                "written-result",
                "written-result",
                "proved"
            ),
            Err("target_binding_mismatch")
        );
        assert_eq!(
            verify_kind(
                "written-result",
                "written-result",
                "open-question",
                "disproved"
            ),
            Err("receipt_evidence_mismatch")
        );
        assert_eq!(
            verify_kind("unsupported", "unsupported", "unsupported", "proved"),
            Err("target_binding_mismatch")
        );
        for verdict in ["source-conflict", "failed"] {
            assert_eq!(
                verify_kind(
                    "written-result",
                    "written-result",
                    "written-result",
                    verdict
                ),
                Err("unknown_receipt_verdict")
            );
        }
    }

    fn verify_kind(
        baseline_kind: &str,
        plan_kind: &str,
        receipt_kind: &str,
        verdict: &str,
    ) -> Verification<String> {
        const PROBLEM_ID: &str = "L4H-20261203-000000-ABCD-Fixed-Proposition";
        const TARGET_ID: &str = "fixed-proposition";
        let fixture: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/proof-receipt-provider.json"
        ))
        .unwrap();
        let run: Run = serde_json::from_value(fixture["attempt"].clone()).unwrap();
        let pull = &run.pull_requests[0];
        let slug = run.repository.full_name.as_str();
        let log = b"original kernel result";
        let target_digest = hash(b"fixed Lean proposition");
        let solution_digest = hash(b"submitted Lean solution");
        let input_digest = hash(b"prepared inputs");
        let toolchain = "leanprover/lean4:v4.35.0";
        let registration = Registration::read(&doc! {
            "problemId": PROBLEM_ID,
            "target": {"id": TARGET_ID, "digest": &target_digest, "baselineSha": &pull.base.sha},
            "repository": {"id": run.repository.id.to_string(), "installationId": "20"},
        })
        .unwrap();
        let attempt = Attempt {
            registration: &registration,
            slug,
            repository: run.repository.id,
            run: run.id,
            attempt: run.run_attempt,
        };
        let identity = json!({
            "repository": slug, "pull_request": pull.number, "contributor": "fixture-author",
            "contributor_id": 234, "base": pull.base.sha, "head": run.head_sha,
            "harness_revision": CHECKER,
        });
        let environment = &fixture["registry"]["environment"];
        let source = json!({"locator": "fixture", "path": "source.md"});
        let target = |kind| {
            json!({
                "kind": kind, "state": "ready", "target_digest": target_digest, "source": source,
            })
        };
        let registry = serde_json::from_value(json!({
            "schema": "mathesis.paper-targets.v1", "repository": slug, "branch": "main",
            "harness_revision": CHECKER, "environment": environment,
            "targets": {TARGET_ID: target(baseline_kind)},
        }))
        .unwrap();
        let plan = json!({
            "schema": SCHEMA, "identity": identity, "branch": "main", "maintenance": false,
            "shards": [{
                "id": TARGET_ID, "target": target(plan_kind), "environment": environment,
                "input_digest": input_digest, "environment_files": {"lean-toolchain": hash(toolchain.as_bytes())},
                "verification": {"target_digest": target_digest, "toolchain": toolchain},
            }],
        });
        let receipt = json!({
            "schema": SCHEMA, "identity": identity, "target": TARGET_ID, "kind": receipt_kind,
            "source": source, "input_digest": input_digest,
            "receipt": {"verdict": verdict, "target_digest": target_digest, "solution_digest": solution_digest, "toolchain": toolchain},
            "comparison": {
                "backend": "lean-lake-comparator.v1", "sandboxed": true, "lean_kernel": true, "nanoda": true,
                "target_digest": target_digest, "solution_digest": solution_digest, "toolchain": toolchain,
                "report_digest": hash(log),
            },
        });
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (path, contents) in [
            ("plan.json", serde_json::to_vec(&plan).unwrap()),
            (
                "proof-output/receipt.json",
                serde_json::to_vec(&receipt).unwrap(),
            ),
            ("proof-output/kernel.log", log.to_vec()),
        ] {
            zip.start_file(path, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(&contents).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        check_archive(&attempt, &run, Some(pull), registry, &bytes)
            .map(|(_, verdict)| verdict.as_str().to_owned())
    }
}
