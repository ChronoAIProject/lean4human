use jsonwebtoken::{Algorithm, EncodingKey, Header};
use reqwest::{Method, Response, StatusCode};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::time::Duration;
use url::Url;

pub const ORGANIZATION: &str = "lean4human";
pub(super) const TEMPLATE: &str = "the-omega-institute/lean4human-prover-template";
const WORKFLOW_EVENT: &str = "workflow_run";

pub struct GitHub {
    pub(super) origin: Url,
    http: reqwest::Client,
    app_id: String,
    installation_id: String,
    key: EncodingKey,
    pub(super) workflow_hook: Option<WorkflowHook>,
}

#[derive(Debug)]
pub struct ConfigError;

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("invalid GitHub App settings for problem provisioning")
    }
}
impl std::error::Error for ConfigError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCode {
    GithubAppNotConfigured,
    InstallationUnavailable,
    InstallationScope,
    InstallationTokenUnavailable,
    TemplateUnavailable,
    TemplateNotEnabled,
    RepositoryUnavailable,
    RepositoryConflict,
    CreationIdentityUnavailable,
    CreationRejected,
    CreationUnconfirmed,
    InitialTreeUnavailable,
    InitialTreeMismatch,
    WorkflowHookNotConfigured,
    WorkflowHookScope,
    WorkflowHookTokenUnavailable,
    WorkflowHookUnavailable,
    WorkflowHookConflict,
    WorkflowHookUnconfirmed,
    TargetWorkspaceConflict,
    TargetFrozenInputUnavailable,
    TargetWriteTokenUnavailable,
    TargetInitializationUnconfirmed,
    TargetReadUnavailable,
    TargetAdmissionConflict,
    TargetPropositionMismatch,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub code: FailureCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    http_status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_id: Option<String>,
    #[serde(skip)]
    transport_unavailable: bool,
}

impl From<FailureCode> for Failure {
    fn from(code: FailureCode) -> Self {
        Self {
            code,
            http_status: None,
            request_id: None,
            transport_unavailable: false,
        }
    }
}

impl Failure {
    pub(crate) fn http_status(&self) -> Option<StatusCode> {
        self.http_status
            .and_then(|status| StatusCode::from_u16(status).ok())
    }

    pub(crate) fn is_transport_unavailable(&self) -> bool {
        self.transport_unavailable
    }

    fn with_transport_error(mut self, error: reqwest::Error) -> Self {
        self.transport_unavailable = error.is_timeout() || error.is_connect();
        self
    }

    fn response(code: FailureCode, response: &Response) -> Self {
        let request_id = response
            .headers()
            .get("x-github-request-id")
            .and_then(|value| value.to_str().ok())
            .filter(|value| {
                !value.is_empty()
                    && value.len() <= 128
                    && value.bytes().all(|b| b.is_ascii_hexdigit() || b == b':')
            })
            .map(str::to_owned);
        Self {
            code,
            http_status: Some(response.status().as_u16()),
            request_id,
            transport_unavailable: false,
        }
    }

    pub fn definitely_rejected(&self) -> bool {
        self.code == FailureCode::CreationRejected
    }
}

#[derive(Deserialize)]
struct Installation {
    id: u64,
    app_id: u64,
    account: InstallationAccount,
    repository_selection: String,
    permissions: Permissions,
    suspended_at: Option<String>,
}

#[derive(Deserialize)]
struct InstallationAccount {
    #[serde(flatten)]
    owner: Owner,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Permissions {
    metadata: Option<String>,
    contents: Option<String>,
    repository_creation: Option<String>,
    repository_hooks: Option<String>,
}

#[derive(Deserialize)]
struct Token {
    token: String,
}

pub(super) struct WorkflowHook {
    endpoint: Url,
    secret: String,
}

impl WorkflowHook {
    fn from_settings(settings: &crate::Settings) -> Option<Self> {
        let mut endpoint =
            crate::identity::endpoint(settings.get("PUBLIC_BASE_URL")?, false).ok()?;
        let secret = settings.get("GITHUB_REPOSITORY_WEBHOOK_SECRET")?;
        if endpoint.path() != "/" || secret.trim().is_empty() {
            return None;
        }
        endpoint.set_path("/api/github/webhook");
        Some(Self {
            endpoint,
            secret: secret.clone(),
        })
    }

    pub(super) fn url(&self, publication: &str) -> Url {
        let mut url = self.endpoint.clone();
        url.query_pairs_mut()
            .append_pair("publication", publication);
        url
    }
}

#[derive(Deserialize)]
struct Hook {
    id: u64,
    name: String,
    active: bool,
    events: Vec<String>,
    config: HookConfig,
}

impl Hook {
    fn matches(&self, url: &Url) -> bool {
        self.id != 0
            && self.name == "web"
            && self.active
            && self.events == [WORKFLOW_EVENT]
            && self.config.matches(url)
    }
}

#[derive(Deserialize)]
struct HookConfig {
    url: Option<String>,
    content_type: Option<String>,
    insecure_ssl: Option<serde_json::Value>,
}

impl HookConfig {
    fn matches(&self, url: &Url) -> bool {
        self.url.as_deref() == Some(url.as_str())
            && self.content_type.as_deref() == Some("json")
            && self
                .insecure_ssl
                .as_ref()
                .is_none_or(|value| value.as_str() == Some("0") || value.as_u64() == Some(0))
    }
}

#[derive(Deserialize)]
pub struct Owner {
    pub id: u64,
    pub login: String,
}

#[derive(Deserialize)]
pub struct Repository {
    pub id: u64,
    pub owner: Owner,
    pub private: bool,
    pub full_name: String,
    pub default_branch: String,
    pub description: Option<String>,
    pub visibility: Option<String>,
    pub template_repository: Option<TemplateRepository>,
    #[serde(default)]
    is_template: bool,
}

#[derive(Deserialize)]
pub struct TemplateRepository {
    pub id: u64,
}

#[derive(Deserialize)]
pub struct Commit {
    pub sha: String,
    pub commit: CommitPayload,
    pub parents: Vec<Parent>,
}

#[derive(Deserialize)]
pub struct CommitPayload {
    pub tree: Tree,
}

#[derive(Deserialize)]
pub struct Tree {
    pub sha: String,
}

#[derive(Deserialize)]
pub struct Parent {
    #[serde(rename = "sha")]
    _sha: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplatePin {
    pub id: String,
    pub commit_sha: String,
    pub tree_sha: String,
}

#[derive(Serialize)]
struct Claims<'a> {
    iat: u64,
    exp: u64,
    iss: &'a str,
}

pub struct Session<'a> {
    pub(super) reader: ReadSession<'a>,
    jwt: String,
    pub owner_id: String,
    pub installation_id: String,
}

pub(super) struct ReadSession<'a> {
    github: &'a GitHub,
    token: String,
}

pub(crate) struct ProofAccess<'a> {
    github: &'a GitHub,
    token: String,
}

impl ProofAccess<'_> {
    pub(crate) fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.github.request(method, path).bearer_auth(&self.token)
    }

    pub(crate) fn raw(&self, path: &str) -> reqwest::RequestBuilder {
        self.github
            .http
            .get(
                self.github
                    .origin
                    .join(path)
                    .expect("fixed GitHub API path"),
            )
            .header("accept", "application/vnd.github.raw+json")
            .header("x-github-api-version", "2022-11-28")
            .bearer_auth(&self.token)
    }

    #[cfg(test)]
    pub(crate) fn is_test_origin(&self, url: &Url) -> bool {
        self.github.origin.scheme() == "http" && self.github.origin.origin() == url.origin()
    }
}

impl GitHub {
    pub fn new(settings: &crate::Settings) -> Result<Option<Self>, ConfigError> {
        let app = settings.get("GITHUB_APP_ID");
        let installation = settings.get("GITHUB_APP_INSTALLATION_ID");
        let key = settings.get("GITHUB_APP_PRIVATE_KEY");
        let (app_id, installation_id, key) = match (app, installation, key) {
            (None, None, None) => return Ok(None),
            (Some(app), Some(installation), Some(key)) => (app, installation, key),
            _ => return Err(ConfigError),
        };
        if !valid_id(app_id) || !valid_id(installation_id) {
            return Err(ConfigError);
        }
        let key = EncodingKey::from_rsa_pem(key.as_bytes()).map_err(|_| ConfigError)?;
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(8))
            .user_agent("lean4human-provisioning")
            .build()
            .map_err(|_| ConfigError)?;
        Ok(Some(Self {
            http,
            origin: Url::parse("https://api.github.com/").expect("constant GitHub origin"),
            app_id: app_id.clone(),
            installation_id: installation_id.clone(),
            key,
            workflow_hook: WorkflowHook::from_settings(settings),
        }))
    }

    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let url = self.origin.join(path).expect("fixed GitHub API path");
        self.request_url(method, url)
    }

    fn request_url(&self, method: Method, url: Url) -> reqwest::RequestBuilder {
        self.http
            .request(method, url)
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28")
    }

    fn app_jwt(&self) -> Result<String, Failure> {
        let now = jsonwebtoken::get_current_timestamp();
        jsonwebtoken::encode(
            &Header::new(Algorithm::RS256),
            &Claims {
                iat: now.saturating_sub(60),
                exp: now + 540,
                iss: &self.app_id,
            },
            &self.key,
        )
        .map_err(|_| FailureCode::InstallationUnavailable.into())
    }

    pub(crate) async fn proof_access(
        &self,
        installation: &str,
        repository: u64,
    ) -> Result<ProofAccess<'_>, Failure> {
        let token = self
            .repository_token(
                installation,
                repository,
                serde_json::json!({"actions": "read", "checks": "read", "contents": "read"}),
            )
            .await?;
        Ok(ProofAccess {
            github: self,
            token,
        })
    }

    pub(super) async fn target_access(
        &self,
        installation: &str,
        repository: u64,
    ) -> Result<ReadSession<'_>, Failure> {
        let token = self
            .repository_token(
                installation,
                repository,
                serde_json::json!({"contents": "read"}),
            )
            .await?;
        Ok(ReadSession {
            github: self,
            token,
        })
    }

    async fn repository_token(
        &self,
        installation: &str,
        repository: u64,
        permissions: serde_json::Value,
    ) -> Result<String, Failure> {
        if installation != self.installation_id || repository == 0 {
            return Err(FailureCode::InstallationScope.into());
        }
        let token: Token = read(
            self.request(
                Method::POST,
                &format!("app/installations/{installation}/access_tokens"),
            )
            .bearer_auth(self.app_jwt()?)
            .json(&serde_json::json!({
                "repository_ids": [repository],
                "permissions": permissions
            })),
            StatusCode::CREATED,
            FailureCode::InstallationTokenUnavailable,
        )
        .await?;
        if token.token.is_empty() {
            return Err(FailureCode::InstallationTokenUnavailable.into());
        }
        Ok(token.token)
    }

    pub async fn installation(&self) -> Result<Session<'_>, Failure> {
        let jwt = self.app_jwt()?;
        let path = format!("app/installations/{}", self.installation_id);
        let installation: Installation = read(
            self.request(Method::GET, &path).bearer_auth(&jwt),
            StatusCode::OK,
            FailureCode::InstallationUnavailable,
        )
        .await?;
        if installation.account.owner.login != ORGANIZATION
            || installation.account.owner.id == 0
            || installation.account.kind != "Organization"
            || installation.id.to_string() != self.installation_id
            || installation.app_id.to_string() != self.app_id
            || installation.repository_selection != "all"
            || installation.suspended_at.is_some()
            || installation.permissions.metadata.as_deref() != Some("read")
            || installation.permissions.repository_creation.as_deref() != Some("write")
            || !matches!(
                installation.permissions.contents.as_deref(),
                Some("read" | "write")
            )
        {
            return Err(FailureCode::InstallationScope.into());
        }
        if installation.permissions.repository_hooks.as_deref() != Some("write") {
            return Err(FailureCode::WorkflowHookScope.into());
        }
        let token: Token = read(
            self.request(Method::POST, &format!("{path}/access_tokens"))
                .bearer_auth(&jwt)
                .json(&serde_json::json!({
                    "permissions": {
                        "metadata": "read",
                        "contents": "read",
                        "repository_creation": "write"
                    }
                })),
            StatusCode::CREATED,
            FailureCode::InstallationTokenUnavailable,
        )
        .await?;
        if token.token.is_empty() {
            return Err(FailureCode::InstallationTokenUnavailable.into());
        }
        Ok(Session {
            reader: ReadSession {
                github: self,
                token: token.token,
            },
            jwt,
            owner_id: installation.account.owner.id.to_string(),
            installation_id: installation.id.to_string(),
        })
    }

    pub async fn template_pin(&self) -> Result<TemplatePin, Failure> {
        let repo: Repository = read(
            self.request(Method::GET, &format!("repos/{TEMPLATE}")),
            StatusCode::OK,
            FailureCode::TemplateUnavailable,
        )
        .await?;
        if repo.id == 0
            || repo.private
            || repo.full_name != TEMPLATE
            || repo.visibility.as_deref().is_some_and(|v| v != "public")
        {
            return Err(FailureCode::TemplateUnavailable.into());
        }
        if !repo.is_template {
            return Err(FailureCode::TemplateNotEnabled.into());
        }
        let commit = self
            .branch_commit(
                &format!("repos/{TEMPLATE}"),
                &repo.default_branch,
                None,
                FailureCode::TemplateUnavailable,
            )
            .await?;
        Ok(TemplatePin {
            id: repo.id.to_string(),
            commit_sha: commit.sha,
            tree_sha: commit.commit.tree.sha,
        })
    }

    async fn branch_commit(
        &self,
        repo_path: &str,
        branch: &str,
        token: Option<&str>,
        error: FailureCode,
    ) -> Result<Commit, Failure> {
        if branch.is_empty() || matches!(branch, "." | "..") {
            return Err(error.into());
        }
        let mut url = self
            .origin
            .join(repo_path)
            .expect("fixed GitHub repository path");
        url.path_segments_mut()
            .expect("GitHub origin is hierarchical")
            .push("commits")
            .push(branch);
        let mut request = self.request_url(Method::GET, url);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        let commit: Commit = read(request, StatusCode::OK, error).await?;
        if valid_sha(&commit.sha) && valid_sha(&commit.commit.tree.sha) {
            Ok(commit)
        } else {
            Err(error.into())
        }
    }
}

impl ReadSession<'_> {
    pub(super) fn target_read(
        &self,
        repository: &Repository,
        path: &str,
    ) -> reqwest::RequestBuilder {
        self.github
            .request(
                Method::GET,
                &format!("repos/{}/{path}", repository.full_name),
            )
            .bearer_auth(&self.token)
    }

    pub(super) fn public_request(&self, url: Url) -> reqwest::RequestBuilder {
        self.github.request_url(Method::GET, url)
    }

    pub(super) fn public_repository_read(
        &self,
        repository: &Repository,
        path: &str,
    ) -> reqwest::RequestBuilder {
        self.github.request(
            Method::GET,
            &format!("repos/{}/{path}", repository.full_name),
        )
    }

    pub async fn repository(&self, name: &str) -> Result<Option<Repository>, Failure> {
        let error = FailureCode::RepositoryUnavailable;
        let response = self
            .github
            .request(Method::GET, &format!("repos/{ORGANIZATION}/{name}"))
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(|_| error)?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        decode(response, StatusCode::OK, error).await.map(Some)
    }

    pub async fn initial_commit(&self, repository: &Repository) -> Result<Commit, Failure> {
        // Read by immutable repository ID so replacement of the name cannot substitute a tree.
        self.github
            .branch_commit(
                &format!("repositories/{}", repository.id),
                &repository.default_branch,
                Some(&self.token),
                FailureCode::InitialTreeUnavailable,
            )
            .await
    }

    pub(super) async fn initial_commit_after_creation(
        &self,
        repository: &Repository,
    ) -> Result<Commit, Failure> {
        let mut result = self.initial_commit(repository).await;
        // GitHub can briefly return 409 while the new repository's branch becomes readable.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
        for delay_ms in [100, 250] {
            if !result
                .as_ref()
                .is_err_and(|error| error.http_status == Some(StatusCode::CONFLICT.as_u16()))
            {
                break;
            }
            let retry = async {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                self.initial_commit(repository).await
            };
            match tokio::time::timeout_at(deadline, retry).await {
                Ok(next) => result = next,
                // Keep the last completed provider response if the retry window closes.
                Err(_) => break,
            }
        }
        result
    }
}

impl Session<'_> {
    pub(super) async fn commit_target_preparation(
        &self,
        repository: &Repository,
        expected_head: &str,
        additions: Vec<serde_json::Value>,
    ) -> Result<(), Failure> {
        let path = format!("app/installations/{}/access_tokens", self.installation_id);
        let error = FailureCode::TargetWriteTokenUnavailable;
        let token: Token = read(
            self.reader
                .github
                .request(Method::POST, &path)
                .bearer_auth(&self.jwt)
                .json(&serde_json::json!({
                    "repository_ids": [repository.id],
                    "permissions": {"contents": "write"}
                })),
            StatusCode::CREATED,
            error,
        )
        .await?;
        if token.token.is_empty() {
            return Err(error.into());
        }
        let error = FailureCode::TargetInitializationUnconfirmed;
        let response: serde_json::Value = read(
            self.reader.github.request(Method::POST, "graphql").bearer_auth(&token.token).json(&serde_json::json!({
                "query": "mutation($input: CreateCommitOnBranchInput!) { createCommitOnBranch(input: $input) { commit { oid } } }",
                "variables": {"input": {
                    "branch": {"repositoryNameWithOwner": repository.full_name, "branchName": repository.default_branch},
                    "expectedHeadOid": expected_head,
                    "message": {"headline": "Prepare the frozen Lean4Human publication"},
                    "fileChanges": {"additions": additions}
                }}
            })),
            StatusCode::OK,
            error,
        ).await?;
        if response.get("errors").is_none()
            && response["data"]["createCommitOnBranch"]["commit"]["oid"]
                .as_str()
                .is_some_and(valid_sha)
        {
            Ok(())
        } else {
            Err(error.into())
        }
    }

    pub async fn generate(&self, name: &str, description: &str) -> Result<Repository, Failure> {
        let response = self
            .reader
            .github
            .request(Method::POST, &format!("repos/{TEMPLATE}/generate"))
            .bearer_auth(&self.reader.token)
            .json(&serde_json::json!({
                "owner": ORGANIZATION,
                "name": name,
                "description": description,
                "include_all_branches": false,
                "private": false
            }))
            .send()
            .await
            .map_err(|_| FailureCode::CreationUnconfirmed)?;
        let error = match response.status().as_u16() {
            400 | 401 | 403 | 404 | 429 => FailureCode::CreationRejected,
            _ => FailureCode::CreationUnconfirmed,
        };
        decode(response, StatusCode::CREATED, error).await
    }

    pub(super) async fn ensure_workflow_hook(
        &self,
        repository: &Repository,
        url: &Url,
        settings: &WorkflowHook,
    ) -> Result<u64, Failure> {
        let path = format!("app/installations/{}/access_tokens", self.installation_id);
        let token: Token = read(
            self.reader
                .github
                .request(Method::POST, &path)
                .bearer_auth(&self.jwt)
                .json(&serde_json::json!({
                    "repository_ids": [repository.id],
                    "permissions": {"repository_hooks": "write"}
                })),
            StatusCode::CREATED,
            FailureCode::WorkflowHookTokenUnavailable,
        )
        .await?;
        if token.token.is_empty() {
            return Err(FailureCode::WorkflowHookTokenUnavailable.into());
        }

        // GitHub's documented hooks route uses the name. The token confines writes to the ID.
        let path = format!("repos/{}/hooks", repository.full_name);
        let mut existing = None;
        for page in 1.. {
            const PAGE_SIZE: usize = 100;
            let hooks: Vec<Hook> = read(
                self.reader
                    .github
                    .request(Method::GET, &path)
                    .bearer_auth(&token.token)
                    .query(&[("per_page", PAGE_SIZE), ("page", page)]),
                StatusCode::OK,
                FailureCode::WorkflowHookUnavailable,
            )
            .await?;
            for hook in &hooks {
                if hook.config.url.as_deref() == Some(url.as_str()) {
                    if existing.is_some() || !hook.matches(url) {
                        return Err(FailureCode::WorkflowHookConflict.into());
                    }
                    existing = Some(hook.id);
                }
            }
            if hooks.len() < PAGE_SIZE {
                break;
            }
        }

        let error = FailureCode::WorkflowHookUnconfirmed;
        if let Some(id) = existing {
            // GitHub masks the secret on read. Reapply it only to this publication's hook.
            let config: HookConfig = read(
                self.reader
                    .github
                    .request(Method::PATCH, &format!("{path}/{id}/config"))
                    .bearer_auth(&token.token)
                    .json(&serde_json::json!({"secret": settings.secret})),
                StatusCode::OK,
                error,
            )
            .await?;
            return if config.matches(url) {
                Ok(id)
            } else {
                Err(FailureCode::WorkflowHookConflict.into())
            };
        }

        // GitHub rejects overlapping events for the same configuration. If the result
        // is ambiguous, the next explicit resume reads the hooks before trying again.
        let hook: Hook = read(
            self.reader
                .github
                .request(Method::POST, &path)
                .bearer_auth(&token.token)
                .json(&serde_json::json!({
                    "name": "web", "active": true, "events": [WORKFLOW_EVENT],
                    "config": {
                        "url": url.as_str(), "content_type": "json", "insecure_ssl": "0",
                        "secret": settings.secret
                    }
                })),
            StatusCode::CREATED,
            error,
        )
        .await?;
        if hook.matches(url) {
            Ok(hook.id)
        } else {
            Err(error.into())
        }
    }
}

fn valid_id(id: &str) -> bool {
    id.parse::<u64>()
        .is_ok_and(|value| value != 0 && value.to_string() == id)
}

pub(super) fn valid_sha(sha: &str) -> bool {
    sha.len() == 40
        && sha
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

async fn read<T: DeserializeOwned>(
    request: reqwest::RequestBuilder,
    status: StatusCode,
    error: FailureCode,
) -> Result<T, Failure> {
    let response = request
        .send()
        .await
        .map_err(|cause| Failure::from(error).with_transport_error(cause))?;
    decode(response, status, error).await
}

pub(super) async fn decode<T: DeserializeOwned>(
    response: Response,
    status: StatusCode,
    error: FailureCode,
) -> Result<T, Failure> {
    let failure = Failure::response(error, &response);
    if response.status() == status {
        response
            .json::<T>()
            .await
            .map_err(|cause| failure.with_transport_error(cause))
    } else {
        Err(failure)
    }
}
