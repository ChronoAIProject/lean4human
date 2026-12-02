mod github;
mod target;

use crate::publishing::Frozen;
use futures_util::TryStreamExt;
use github::{
    Failure, FailureCode, GitHub, ReadSession, Repository, Session, TemplatePin, WorkflowHook,
    ORGANIZATION,
};
use mongodb::{
    bson::{doc, oid::ObjectId, serialize_to_document},
    options::{CollectionOptions, WriteConcern},
    Collection, Database,
};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use url::Url;

pub use github::ConfigError;
pub(crate) use github::ProofAccess;
const CREATION_PREFIX: &str = "Lean4Human publication ";

pub struct ProblemProvisioner {
    problems: Collection<Publication>,
    github: Option<GitHub>,
}

#[derive(Debug)]
pub enum ResumeError {
    Database,
    NotPublished,
    Changed,
}

#[derive(Debug, Deserialize)]
struct Publication {
    #[serde(rename = "_id")]
    id: ObjectId,
    number: Option<i64>,
    #[serde(rename = "researchId")]
    research_id: Option<String>,
    provisioning: Option<Status>,
    repository: Option<VerifiedRepository>,
    frozen: Option<Frozen>,
}

impl Publication {
    fn bind(&self, filter: &mut mongodb::bson::Document) -> Result<String, ResumeError> {
        let alias = match &self.research_id {
            Some(value) => {
                let claim = crate::research_ids::ResearchId::parse(value)
                    .filter(|id| id.kind == "claim" && id.version.is_none())
                    .ok_or(ResumeError::NotPublished)?;
                filter.insert("researchId", value.as_str());
                let alias = if claim.namespace == "1" {
                    claim.serial.parse::<i64>().ok()
                } else {
                    None
                };
                if self.number.is_some() && self.number != alias {
                    return Err(ResumeError::NotPublished);
                }
                alias
            }
            None => {
                let number = self
                    .number
                    .filter(|n| *n > 0)
                    .ok_or(ResumeError::NotPublished)?;
                filter.insert("number", doc! {"$type": "long", "$eq": number});
                Some(number)
            }
        };
        Ok(match alias {
            Some(n) => format!("problem-{n:06}"),
            None => format!("problem-record-{}", self.id.to_hex()),
        })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Status {
    revision: i64,
    #[serde(flatten)]
    checkpoint: Checkpoint,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Failure>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(
    tag = "step",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum Checkpoint {
    Preparing,
    CreatingRepository {
        intent: Intent,
    },
    VerifyingInitialTree {
        intent: Intent,
        repository_id: String,
    },
    ConfiguringWorkflowHook {
        intent: Intent,
        verified: Box<VerifiedRepository>,
        url: Url,
    },
    AwaitingTarget {
        intent: Intent,
        workflow_hook_id: Option<String>,
    },
    Ready {
        intent: Intent,
        workflow_hook_id: String,
    },
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Intent {
    owner_id: String,
    template: TemplatePin,
    description: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct VerifiedRepository {
    id: String,
    installation_id: String,
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    publication_slug: Option<String>,
    default_branch: String,
    initial_commit_sha: String,
    initial_tree_sha: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    publication_commit_sha: Option<String>,
}

impl VerifiedRepository {
    fn publication_slug(&self) -> Result<&str, Failure> {
        self.publication_slug
            .as_deref()
            .or_else(|| self.url.strip_prefix("https://github.com/"))
            .ok_or_else(|| FailureCode::RepositoryUnavailable.into())
    }

    fn refresh_url(&mut self, repository: &Repository) -> Result<(), Failure> {
        let url = format!("https://github.com/{}", repository.full_name);
        if self.url != url {
            if self.publication_slug.is_none() {
                self.publication_slug = Some(self.publication_slug()?.to_owned());
            }
            self.url = url;
        }
        Ok(())
    }
}

pub(crate) use target::{publication_url, PublisherRun, PUBLISH_WORKFLOW};

impl ProblemProvisioner {
    pub(crate) async fn proof_access(
        &self,
        installation: &str,
        repository: u64,
    ) -> Option<ProofAccess<'_>> {
        self.github
            .as_ref()?
            .proof_access(installation, repository)
            .await
            .ok()
    }

    pub(crate) fn configured(&self) -> bool {
        self.github.is_some()
    }

    pub fn new(db: &Database, settings: &crate::Settings) -> Result<Self, ConfigError> {
        let options = CollectionOptions::builder()
            .write_concern(
                WriteConcern::builder()
                    .w(mongodb::options::Acknowledgment::Majority)
                    .journal(true)
                    .build(),
            )
            .build();
        Ok(Self {
            problems: db.collection_with_options("proofProblems", options),
            github: GitHub::new(settings)?,
        })
    }

    /// Called after the admin flow has authorized access and frozen a numbered publication.
    /// An explicit retry resumes the persisted step for that same MongoDB object.
    pub async fn resume(&self, id: ObjectId) -> Result<Status, ResumeError> {
        let mut filter = doc! {
            "_id": id,
            "stage": {"$in": ["queued", "provisioning", "failed"]},
        };
        let publication = self
            .problems
            .find_one(filter.clone())
            .projection(doc! {"number": 1, "researchId": 1, "provisioning": 1, "repository": 1, "frozen": 1})
            .await
            .map_err(|_| ResumeError::Database)?
            .ok_or(ResumeError::NotPublished)?;
        let name = publication.bind(&mut filter)?;
        let status = match publication.provisioning {
            Some(status) => {
                filter.insert("provisioning.revision", status.revision);
                status
            }
            None => {
                filter.insert("provisioning", doc! {"$exists": false});
                Status {
                    revision: 0,
                    checkpoint: Checkpoint::Preparing,
                    error: None,
                }
            }
        };
        let mut attempt = Attempt {
            service: self,
            name,
            filter,
            status,
            frozen: publication.frozen,
        };
        match attempt.run(publication.repository).await {
            Ok(status) => Ok(status),
            Err(AttemptError::State(error)) => Err(error),
            Err(AttemptError::GitHub(error)) => attempt.record_failure(error).await,
        }
    }

    pub(crate) async fn repository_renamed(
        &self,
        id: u64,
        installation: Option<u64>,
    ) -> Result<bool, ResumeError> {
        let Some(github) = &self.github else {
            return Ok(false);
        };
        let mut filter =
            doc! {"repository.id": id.to_string(), "stage": "ready", "provisioning.step": "ready"};
        if let Some(installation) = installation {
            filter.insert("repository.installationId", installation.to_string());
        }
        let Some(publication) = self
            .problems
            .find_one(filter.clone())
            .await
            .map_err(|_| ResumeError::Database)?
        else {
            return Ok(false);
        };
        let (
            Some(mut verified),
            Some(Status {
                checkpoint: Checkpoint::Ready { intent, .. },
                ..
            }),
        ) = (publication.repository, publication.provisioning)
        else {
            return Ok(false);
        };
        let reader = github
            .target_access(&verified.installation_id, id)
            .await
            .map_err(|_| ResumeError::Changed)?;
        let repository = reader
            .repository_by_id(&verified.id)
            .await
            .map_err(|_| ResumeError::Changed)?;
        check_identity("", &repository, &intent, Some(&verified.id))
            .map_err(|_| ResumeError::Changed)?;
        let old_url = verified.url.clone();
        verified
            .refresh_url(&repository)
            .map_err(|_| ResumeError::Changed)?;
        if old_url == verified.url {
            return Ok(false);
        }
        filter.insert("_id", publication.id);
        filter.insert("repository.url", &old_url);
        // Update links only when their original prefix belongs to this repository.
        let old_prefix = format!("{old_url}/");
        let fields = doc! {
            "repository.url": &verified.url, "repository.publicationSlug": verified.publication_slug,
            "target.contributionUrl": {"$cond": [
                {"$eq": [{"$indexOfBytes": [{"$ifNull": ["$target.contributionUrl", ""]}, &old_prefix]}, 0]},
                {"$replaceOne": {"input": "$target.contributionUrl", "find": &old_prefix, "replacement": format!("{}/", verified.url)}},
                "$target.contributionUrl"
            ]}
        };
        Ok(self
            .problems
            .update_one(filter, vec![doc! {"$set": fields}])
            .await
            .map_err(|_| ResumeError::Database)?
            .matched_count
            == 1)
    }

    pub(crate) async fn publisher_completed(
        &self,
        repository_id: u64,
        installation_id: Option<u64>,
        run: PublisherRun<'_>,
    ) -> Result<bool, ResumeError> {
        let Some(github) = &self.github else {
            return Ok(false);
        };
        let mut filter = doc! {
            "stage": {"$in": ["provisioning", "failed"]},
            "provisioning.step": "awaiting_target",
            "provisioning.workflowHookId": {"$type": "string"},
            "repository.id": repository_id.to_string(),
            "repository.publicationCommitSha": {"$type": "string"},
        };
        if let Some(installation_id) = installation_id {
            filter.insert("repository.installationId", installation_id.to_string());
        }
        let mut matches = self
            .problems
            .find(filter.clone())
            .limit(2)
            .projection(doc! {"number": 1, "researchId": 1, "provisioning": 1, "repository": 1, "frozen": 1})
            .await
            .map_err(|_| ResumeError::Database)?;
        let Some(publication) = matches
            .try_next()
            .await
            .map_err(|_| ResumeError::Database)?
        else {
            return Ok(false);
        };
        let name = publication.bind(&mut filter)?;
        let Publication {
            id,
            provisioning: Some(status),
            repository: Some(mut verified),
            frozen: Some(frozen),
            ..
        } = publication
        else {
            return Ok(false);
        };
        if matches
            .try_next()
            .await
            .map_err(|_| ResumeError::Database)?
            .is_some()
        {
            return Err(ResumeError::Database);
        }
        let Checkpoint::AwaitingTarget {
            intent,
            workflow_hook_id: Some(hook_id),
        } = status.checkpoint.clone()
        else {
            return Ok(false);
        };
        if hook_id.parse::<u64>().ok().filter(|id| *id > 0).is_none()
            || frozen.lean_statement.trim().is_empty()
        {
            return Ok(false);
        }
        filter.insert("_id", id);
        filter.insert("provisioning.revision", status.revision);
        filter.insert(
            "repository.installationId",
            verified.installation_id.clone(),
        );
        filter.insert(
            "repository.publicationCommitSha",
            verified.publication_commit_sha.as_deref(),
        );
        let attempt = Attempt {
            service: self,
            name,
            filter,
            status,
            frozen: None,
        };
        // An incoming run can only read an already initialized publication.
        let read = async {
            let reader = github
                .target_access(&verified.installation_id, repository_id)
                .await?;
            let repository = attempt.read_repository(&reader, &intent, &verified).await?;
            verified.refresh_url(&repository)?;
            let lean = target::lean_file(&frozen);
            target::read_after_publisher(
                &reader,
                &repository,
                &verified,
                &run,
                &lean,
                frozen.source_evidence.as_ref(),
            )
            .await
        };
        let Ok(Some(target)) = read.await else {
            return Ok(false);
        };
        match attempt.mark_ready(intent, hook_id, &verified, target).await {
            Ok(_) => Ok(true),
            Err(ResumeError::Changed) => Ok(false),
            Err(error) => Err(error),
        }
    }
}

struct Attempt<'a> {
    service: &'a ProblemProvisioner,
    name: String,
    filter: mongodb::bson::Document,
    status: Status,
    frozen: Option<Frozen>,
}

enum AttemptError {
    State(ResumeError),
    GitHub(Failure),
}

impl From<ResumeError> for AttemptError {
    fn from(error: ResumeError) -> Self {
        Self::State(error)
    }
}

impl From<Failure> for AttemptError {
    fn from(error: Failure) -> Self {
        Self::GitHub(error)
    }
}

impl From<FailureCode> for AttemptError {
    fn from(error: FailureCode) -> Self {
        Self::GitHub(error.into())
    }
}

fn check_identity(
    name: &str,
    repository: &Repository,
    intent: &Intent,
    expected_id: Option<&str>,
) -> Result<(), Failure> {
    let identity_matches = repository.id != 0
        && repository.owner.id.to_string() == intent.owner_id
        && repository.owner.login == ORGANIZATION
        && repository
            .full_name
            .split_once('/')
            .is_some_and(|(owner, name)| {
                owner == ORGANIZATION
                    && !name.is_empty()
                    && name != "."
                    && name != ".."
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            })
        && !repository.private
        && repository
            .visibility
            .as_deref()
            .is_none_or(|value| value == "public")
        && repository
            .template_repository
            .as_ref()
            .is_none_or(|template| template.id.to_string() == intent.template.id);
    // The saved creation marker binds the generation request before we know the repository ID.
    let creation_matches = match expected_id {
        Some(id) => repository.id.to_string() == id,
        None => {
            repository.full_name == format!("{ORGANIZATION}/{}", name)
                && repository.description.as_deref() == Some(intent.description.as_str())
        }
    };
    if identity_matches && creation_matches {
        Ok(())
    } else {
        Err(FailureCode::RepositoryConflict.into())
    }
}

impl Attempt<'_> {
    async fn run(
        &mut self,
        saved_repository: Option<VerifiedRepository>,
    ) -> Result<Status, AttemptError> {
        let github = self
            .service
            .github
            .as_ref()
            .ok_or(FailureCode::GithubAppNotConfigured)?;
        let hook = github
            .workflow_hook
            .as_ref()
            .ok_or(FailureCode::WorkflowHookNotConfigured)?;
        let session = github.installation().await?;
        let (intent, repository, expected_id, just_created) = match self.status.checkpoint.clone() {
            Checkpoint::Preparing => {
                if session.reader.repository(&self.name).await?.is_some() {
                    return Err(FailureCode::RepositoryConflict.into());
                }
                let template = github.template_pin().await?;
                let mut random = [0_u8; 16];
                SystemRandom::new()
                    .fill(&mut random)
                    .map_err(|_| FailureCode::CreationIdentityUnavailable)?;
                let description = format!(
                    "{CREATION_PREFIX}{}",
                    base64::Engine::encode(
                        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
                        random
                    )
                );
                let intent = Intent {
                    owner_id: session.owner_id.clone(),
                    template,
                    description,
                };
                // Only the writer of the durable intent may submit this creation request.
                self.advance(Checkpoint::CreatingRepository {
                    intent: intent.clone(),
                })
                .await?;
                let repository = match session.generate(&self.name, &intent.description).await {
                    Ok(repository) => repository,
                    Err(error) if error.definitely_rejected() => {
                        return self
                            .persist(
                                self.transition(Checkpoint::Preparing, Some(error)),
                                None,
                                None,
                            )
                            .await
                            .map_err(Into::into);
                    }
                    Err(error) => return Err(error.into()),
                };
                (intent, repository, None, true)
            }
            Checkpoint::CreatingRepository { intent } => {
                if session.owner_id != intent.owner_id {
                    return Err(FailureCode::InstallationScope.into());
                }
                let repository = session
                    .reader
                    .repository(&self.name)
                    .await?
                    .ok_or(FailureCode::CreationUnconfirmed)?;
                (intent, repository, None, false)
            }
            Checkpoint::VerifyingInitialTree {
                intent,
                repository_id,
            } => {
                if session.owner_id != intent.owner_id {
                    return Err(FailureCode::InstallationScope.into());
                }
                let repository = session.reader.repository_by_id(&repository_id).await?;
                (intent, repository, Some(repository_id), false)
            }
            Checkpoint::ConfiguringWorkflowHook {
                intent,
                mut verified,
                url,
            } => {
                if Self::hook_url(hook, &intent)? != url {
                    return Err(FailureCode::WorkflowHookConflict.into());
                }
                let repository = self
                    .verified_repository(&session, &intent, &verified)
                    .await?;
                verified.refresh_url(&repository)?;
                return self
                    .finish_workflow_hook(&session, &repository, *verified, intent, &url, hook)
                    .await;
            }
            Checkpoint::AwaitingTarget {
                intent,
                workflow_hook_id,
            } => {
                // A publication created before hook provisioning already has initial-tree evidence.
                let mut verified = saved_repository.ok_or(FailureCode::RepositoryUnavailable)?;
                let repository = self
                    .verified_repository(&session, &intent, &verified)
                    .await?;
                verified.refresh_url(&repository)?;
                if let Some(hook_id) = workflow_hook_id {
                    return self
                        .finish_target(&session, &repository, &verified, intent, hook_id)
                        .await;
                }
                return self
                    .start_workflow_hook(&session, &repository, verified, intent, hook)
                    .await;
            }
            Checkpoint::Ready { .. } => return Err(ResumeError::NotPublished.into()),
        };

        check_identity(&self.name, &repository, &intent, expected_id.as_deref())?;
        let repository_id = repository.id.to_string();
        if expected_id.is_none() {
            self.advance(Checkpoint::VerifyingInitialTree {
                intent: intent.clone(),
                repository_id: repository_id.clone(),
            })
            .await?;
        }
        let commit = if just_created {
            session
                .reader
                .initial_commit_after_creation(&repository)
                .await?
        } else {
            session.reader.initial_commit(&repository).await?
        };
        if !commit.parents.is_empty() || commit.commit.tree.sha != intent.template.tree_sha {
            return Err(FailureCode::InitialTreeMismatch.into());
        }
        let verified = VerifiedRepository {
            id: repository_id,
            installation_id: session.installation_id.clone(),
            url: format!("https://github.com/{}", repository.full_name),
            publication_slug: None,
            default_branch: repository.default_branch.clone(),
            initial_commit_sha: commit.sha,
            initial_tree_sha: intent.template.tree_sha.clone(),
            publication_commit_sha: None,
        };
        self.start_workflow_hook(&session, &repository, verified, intent, hook)
            .await
    }

    fn hook_url(hook: &WorkflowHook, intent: &Intent) -> Result<Url, FailureCode> {
        // The existing random creation identifier keeps each managed hook URL distinct.
        let publication = intent
            .description
            .strip_prefix(CREATION_PREFIX)
            .filter(|value| !value.is_empty())
            .ok_or(FailureCode::CreationIdentityUnavailable)?;
        Ok(hook.url(publication))
    }

    async fn verified_repository(
        &self,
        session: &Session<'_>,
        intent: &Intent,
        verified: &VerifiedRepository,
    ) -> Result<Repository, AttemptError> {
        if session.owner_id != intent.owner_id
            || session.installation_id != verified.installation_id
        {
            return Err(FailureCode::InstallationScope.into());
        }
        Ok(self
            .read_repository(&session.reader, intent, verified)
            .await?)
    }

    async fn read_repository(
        &self,
        reader: &ReadSession<'_>,
        intent: &Intent,
        verified: &VerifiedRepository,
    ) -> Result<Repository, Failure> {
        let repository = reader.repository_by_id(&verified.id).await?;
        check_identity(&self.name, &repository, intent, Some(&verified.id))?;
        Ok(repository)
    }

    async fn start_workflow_hook(
        &mut self,
        session: &Session<'_>,
        repository: &Repository,
        verified: VerifiedRepository,
        intent: Intent,
        hook: &WorkflowHook,
    ) -> Result<Status, AttemptError> {
        let url = Self::hook_url(hook, &intent)?;
        self.advance(Checkpoint::ConfiguringWorkflowHook {
            intent: intent.clone(),
            verified: Box::new(verified.clone()),
            url: url.clone(),
        })
        .await?;
        self.finish_workflow_hook(session, repository, verified, intent, &url, hook)
            .await
    }

    async fn finish_workflow_hook(
        &mut self,
        session: &Session<'_>,
        repository: &Repository,
        verified: VerifiedRepository,
        intent: Intent,
        url: &Url,
        hook: &WorkflowHook,
    ) -> Result<Status, AttemptError> {
        let hook_id = session
            .ensure_workflow_hook(repository, url, hook)
            .await?
            .to_string();
        self.status = self
            .persist(
                self.transition(
                    Checkpoint::AwaitingTarget {
                        intent: intent.clone(),
                        workflow_hook_id: Some(hook_id.clone()),
                    },
                    None,
                ),
                Some(&verified),
                None,
            )
            .await?;
        self.filter
            .insert("provisioning.revision", self.status.revision);
        self.finish_target(session, repository, &verified, intent, hook_id)
            .await
    }

    async fn finish_target(
        &mut self,
        session: &Session<'_>,
        repository: &Repository,
        verified: &VerifiedRepository,
        intent: Intent,
        workflow_hook_id: String,
    ) -> Result<Status, AttemptError> {
        let frozen = self
            .frozen
            .as_ref()
            .filter(|frozen| !frozen.lean_statement.trim().is_empty())
            .ok_or(FailureCode::TargetFrozenInputUnavailable)?;
        let lean = target::lean_file(frozen);
        let workspace = target::initialize(session, repository, verified, frozen, &lean).await?;
        let awaiting = Checkpoint::AwaitingTarget {
            intent: intent.clone(),
            workflow_hook_id: Some(workflow_hook_id.clone()),
        };
        if verified.publication_commit_sha.is_none() {
            let mut verified = verified.clone();
            verified.publication_commit_sha = Some(workspace.publication_commit.clone());
            self.status = self
                .persist(
                    self.transition(awaiting.clone(), None),
                    Some(&verified),
                    None,
                )
                .await?;
            self.filter
                .insert("provisioning.revision", self.status.revision);
        }

        let Some(target) = target::read_ready(
            &session.reader,
            repository,
            verified,
            workspace,
            &lean,
            frozen.source_evidence.as_ref(),
        )
        .await?
        else {
            if self.status.error.is_none() {
                return Ok(self.status.clone());
            }
            return self
                .persist(
                    Status {
                        error: None,
                        ..self.status.clone()
                    },
                    None,
                    None,
                )
                .await
                .map_err(Into::into);
        };
        self.mark_ready(intent, workflow_hook_id, verified, target)
            .await
            .map_err(Into::into)
    }

    async fn mark_ready(
        &self,
        intent: Intent,
        workflow_hook_id: String,
        verified: &VerifiedRepository,
        target: target::Target,
    ) -> Result<Status, ResumeError> {
        self.persist(
            self.transition(
                Checkpoint::Ready {
                    intent,
                    workflow_hook_id,
                },
                None,
            ),
            Some(verified),
            Some(target),
        )
        .await
    }

    async fn advance(&mut self, checkpoint: Checkpoint) -> Result<(), ResumeError> {
        self.status = self
            .persist(self.transition(checkpoint, None), None, None)
            .await?;
        self.filter.remove("provisioning");
        self.filter
            .insert("provisioning.revision", self.status.revision);
        Ok(())
    }

    fn transition(&self, checkpoint: Checkpoint, error: Option<Failure>) -> Status {
        Status {
            revision: self.status.revision + 1,
            checkpoint,
            error,
        }
    }

    async fn record_failure(&self, error: Failure) -> Result<Status, ResumeError> {
        // A failed read on another replica must leave a concurrent successful transition valid.
        self.persist(
            Status {
                revision: self.status.revision,
                checkpoint: self.status.checkpoint.clone(),
                error: Some(error),
            },
            None,
            None,
        )
        .await
    }

    async fn persist(
        &self,
        status: Status,
        repository: Option<&VerifiedRepository>,
        target: Option<target::Target>,
    ) -> Result<Status, ResumeError> {
        let stage = if target.is_some() {
            "ready"
        } else if status.error.is_some() {
            "failed"
        } else {
            "provisioning"
        };
        let mut fields = doc! {
            "stage": stage,
            "provisioning": serialize_to_document(&status).map_err(|_| ResumeError::Database)?,
        };
        if let Some(repository) = repository {
            fields.insert(
                "repository",
                serialize_to_document(repository).map_err(|_| ResumeError::Database)?,
            );
        }
        if let Some(target) = target {
            fields.insert(
                "target",
                serialize_to_document(&target).map_err(|_| ResumeError::Database)?,
            );
        }
        let result = self
            .service
            .problems
            .update_one(self.filter.clone(), doc! {"$set": fields})
            .await
            .map_err(|_| ResumeError::Database)?;
        if result.matched_count == 1 {
            Ok(status)
        } else {
            Err(ResumeError::Changed)
        }
    }
}

#[cfg(test)]
#[path = "../tests/provisioning.rs"]
pub(crate) mod tests;
