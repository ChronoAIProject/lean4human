use jsonwebtoken::{Algorithm, EncodingKey, Header};
use reqwest::{Method, Response, StatusCode};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::time::Duration;
use url::Url;

pub const ORGANIZATION: &str = "lean4human";
const TEMPLATE: &str = "the-omega-institute/lean4human-prover-template";

pub struct GitHub {
    pub(super) origin: Url,
    http: reqwest::Client,
    app_id: String,
    installation_id: String,
    key: EncodingKey,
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
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub code: FailureCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    http_status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_id: Option<String>,
}

impl From<FailureCode> for Failure {
    fn from(code: FailureCode) -> Self {
        Self {
            code,
            http_status: None,
            request_id: None,
        }
    }
}

impl Failure {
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
}

#[derive(Deserialize)]
struct Token {
    token: String,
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
    github: &'a GitHub,
    token: String,
    pub owner_id: String,
    pub installation_id: String,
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

    pub async fn installation(&self) -> Result<Session<'_>, Failure> {
        let now = jsonwebtoken::get_current_timestamp();
        let jwt = jsonwebtoken::encode(
            &Header::new(Algorithm::RS256),
            &Claims {
                iat: now.saturating_sub(60),
                exp: now + 540,
                iss: &self.app_id,
            },
            &self.key,
        )
        .map_err(|_| FailureCode::InstallationUnavailable)?;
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
            github: self,
            token: token.token,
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

impl Session<'_> {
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

    pub async fn generate(&self, name: &str, description: &str) -> Result<Repository, Failure> {
        let response = self
            .github
            .request(Method::POST, &format!("repos/{TEMPLATE}/generate"))
            .bearer_auth(&self.token)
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
}

fn valid_id(id: &str) -> bool {
    id.parse::<u64>()
        .is_ok_and(|value| value != 0 && value.to_string() == id)
}

fn valid_sha(sha: &str) -> bool {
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
    let response = request.send().await.map_err(|_| error)?;
    decode(response, status, error).await
}

async fn decode<T: DeserializeOwned>(
    response: Response,
    status: StatusCode,
    error: FailureCode,
) -> Result<T, Failure> {
    let failure = Failure::response(error, &response);
    if response.status() == status {
        response.json::<T>().await.map_err(|_| failure)
    } else {
        Err(failure)
    }
}
