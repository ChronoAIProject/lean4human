use super::*;
use crate::{
    problems::{github_link, repository_url},
    proofs::{positive_proofs, proof_binding, sha},
    research_ids::{allocate, authorize_namespace, duplicate, successor, ResearchId},
};
use axum::{
    extract::{rejection::JsonRejection, DefaultBodyLimit, Path, Query},
    http::Method,
};
use futures_util::TryStreamExt;
use mongodb::{
    bson::{self, doc, Bson, Document},
    Collection, IndexModel,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use tokio::sync::OnceCell;
use url::Url;
use utoipa::ToSchema;

const MAX_BODY: usize = 64 * 1024;
const PAGE: usize = 20;
const MAX_TIME: Duration = Duration::from_secs(3);
const BAD_RECORD: ApiError = ApiError(
    StatusCode::SERVICE_UNAVAILABLE,
    "research_record_unavailable",
);
const CONFLICT: ApiError = ApiError(StatusCode::CONFLICT, "research_version_conflict");

/// The history index orders arbitrary-width decimal versions by length, then digits.
#[derive(Default)]
pub(crate) struct Versions {
    versions: OnceCell<Collection<StoredVersion>>,
    claim_links: OnceCell<Collection<ClaimLink>>,
}

impl Versions {
    async fn collection(&self, app: &App) -> Result<&Collection<StoredVersion>> {
        self.versions
            .get_or_try_init(|| async {
                let collection = app
                    .store
                    .durable_collection("researchVersions")
                    .clone_with_type();
                collection
                    .create_indexes([
                        IndexModel::builder()
                            .keys(doc! {"objectId": 1, "versionDigits": -1, "version": -1})
                            .build(),
                        IndexModel::builder()
                            .keys(doc! {"content.relations.id": 1, "_id": 1})
                            .build(),
                    ])
                    .await?;
                Ok(collection)
            })
            .await
    }

    async fn links(&self, app: &App) -> Result<&Collection<ClaimLink>> {
        self.claim_links
            .get_or_try_init(|| async {
                let collection = app
                    .store
                    .durable_collection("researchClaimLinks")
                    .clone_with_type();
                collection
                    .create_indexes([
                        IndexModel::builder()
                            .keys(doc! {"from": 1, "_id": 1})
                            .build(),
                        IndexModel::builder()
                            .keys(doc! {"relation.id": 1, "_id": 1})
                            .build(),
                    ])
                    .await?;
                Ok(collection)
            })
            .await
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum RelationKind {
    Contains,
    Cites,
    DependsOn,
    Supersedes,
    Formalizes,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Relation {
    kind: RelationKind,
    /// Stable claim/theory ID or an exact work/formal version, according to kind.
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    locator: Option<String>,
}

#[derive(Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Citation {
    citation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    doi: Option<String>,
    /// arXiv identifier with an explicit vN suffix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    arxiv: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    locator: Option<String>,
}

#[derive(Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FormalSource {
    url: String,
    sha256: String,
    /// Public description of the declared Lean environment.
    environment: String,
}

#[derive(Debug, Deserialize, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Content {
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    subjects: Vec<String>,
    #[serde(default)]
    citations: Vec<Citation>,
    #[serde(default)]
    relations: Vec<Relation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    formal_source: Option<FormalSource>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Create {
    namespace: String,
    kind: String,
    /// Stable key scoped to the authenticated publisher, namespace and kind.
    reservation: String,
    content: Content,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PublishVersion {
    /// Exact current version ID, retained for any retry of this publication.
    previous: String,
    content: Content,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct StoredVersion {
    #[serde(rename = "_id")]
    id: String,
    object_id: String,
    version: String,
    version_digits: i32,
    content: Content,
}

impl StoredVersion {
    fn new(object_id: &str, version: &str, content: Content) -> Result<Self> {
        let id = format!("{object_id}@{version}");
        if ResearchId::parse(&id).is_none() {
            return Err(invalid("research_id_budget_exceeded"));
        }
        Ok(Self {
            id,
            object_id: object_id.to_owned(),
            version: version.to_owned(),
            version_digits: version.len() as i32,
            content,
        })
    }

    fn view(self) -> Value {
        let mut view = json!({"id": self.id, "objectId": self.object_id, "content": self.content});
        if self.content.formal_source.is_some() {
            view["verification"] = json!("unverified");
        }
        view
    }
}

fn object_id(id: &ResearchId) -> String {
    format!("l4h:1:{}:{}:{}", id.namespace, id.kind, id.serial)
}

fn public_https(value: &str) -> bool {
    text(value, 4096)
        && Url::parse(value).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
        })
}

fn text(value: &str, max: usize) -> bool {
    !value.trim().is_empty()
        && value.len() <= max
        && !value
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
}

fn hex(value: &str, digits: usize) -> bool {
    value.len() == digits
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn key_digest(key: Value) -> String {
    ring::digest::digest(&ring::digest::SHA256, key.to_string().as_bytes())
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn decimal(value: &str) -> bool {
    !value.is_empty() && !value.starts_with('0') && value.bytes().all(|b| b.is_ascii_digit())
}

fn versioned_arxiv(value: &str) -> bool {
    let Some((id, version)) = value.rsplit_once('v') else {
        return false;
    };
    decimal(version)
        && match id.split_once('/') {
            Some((archive, number)) => {
                !archive.is_empty()
                    && archive
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
                    && number.len() == 7
                    && number.bytes().all(|b| b.is_ascii_digit())
            }
            None => id.split_once('.').is_some_and(|(month, number)| {
                month.len() == 4
                    && (4..=5).contains(&number.len())
                    && month
                        .bytes()
                        .chain(number.bytes())
                        .all(|b| b.is_ascii_digit())
            }),
        }
}

impl Content {
    fn validate(&self, object: &str, kind: &str) -> Result<()> {
        if !text(&self.title, 512)
            || (!self.description.is_empty() && !text(&self.description, 32 * 1024))
            || self.subjects.len() > 16
            || self.subjects.iter().any(|subject| !text(subject, 192))
            || self.relations.len() > 32
            || self.citations.len() > 16
        {
            return Err(invalid("invalid_research_content"));
        }
        for citation in &self.citations {
            if !text(&citation.citation, 2048)
                || citation.locator.as_ref().is_some_and(|s| !text(s, 1024))
                || citation.url.as_ref().is_some_and(|s| !public_https(s))
                || citation.arxiv.as_ref().is_some_and(|s| !versioned_arxiv(s))
                || citation.doi.as_ref().is_some_and(|doi| {
                    !text(doi, 1024)
                        || !doi.starts_with("10.")
                        || !doi
                            .split_once('/')
                            .is_some_and(|(_, suffix)| !suffix.is_empty())
                        || doi.chars().any(char::is_whitespace)
                })
            {
                return Err(invalid("invalid_research_citation"));
            }
        }
        let mut seen = HashSet::new();
        for relation in &self.relations {
            validate_relation(object, kind, relation)?;
            if !seen.insert((relation.kind, &relation.id)) {
                return Err(invalid("duplicate_research_relation"));
            }
        }
        match (&self.formal_source, kind) {
            (Some(source), "formal")
                if public_https(&source.url)
                    && hex(&source.sha256, 64)
                    && text(&source.environment, 4096)
                    && self
                        .relations
                        .iter()
                        .filter(|r| r.kind == RelationKind::Formalizes)
                        .count()
                        == 1 =>
            {
                Ok(())
            }
            (None, "work" | "theory") => Ok(()),
            _ => Err(invalid("invalid_research_formal_source")),
        }
    }

    fn formalizes(&self) -> Option<&str> {
        self.relations
            .iter()
            .find(|r| r.kind == RelationKind::Formalizes)
            .map(|r| r.id.as_str())
    }
}

fn validate_relation(source: &str, kind: &str, relation: &Relation) -> Result<()> {
    let id = ResearchId::parse(&relation.id).ok_or_else(|| invalid("invalid_research_relation"))?;
    let allowed = matches!(
        (relation.kind, kind, id.kind.as_str(), id.version.is_some()),
        (RelationKind::Contains, "theory", "work", true)
            | (RelationKind::Contains, "theory" | "work", "claim", false)
            | (RelationKind::Formalizes, "formal", "claim", false)
            | (RelationKind::Cites, _, "work" | "formal", true)
            | (RelationKind::Cites, _, "theory" | "claim", false)
            | (RelationKind::DependsOn, "claim", "claim", false)
            | (
                RelationKind::DependsOn,
                "theory" | "work" | "formal",
                "claim" | "theory",
                false
            )
            | (
                RelationKind::DependsOn,
                "theory" | "work" | "formal",
                "work" | "formal",
                true
            )
            | (RelationKind::Supersedes, "claim", "claim", false)
    );
    if !allowed
        || object_id(&id) == source
        || relation
            .locator
            .as_ref()
            .is_some_and(|value| !text(value, 1024))
    {
        return Err(invalid("invalid_research_relation"));
    }
    Ok(())
}

fn read_json<T>(body: std::result::Result<Json<T>, JsonRejection>) -> Result<T> {
    match body {
        Ok(Json(body)) => Ok(body),
        Err(error) => match error.status() {
            StatusCode::PAYLOAD_TOO_LARGE => {
                Err(ApiError(error.status(), "research_request_too_large"))
            }
            StatusCode::UNSUPPORTED_MEDIA_TYPE => Err(ApiError(error.status(), "expected_json")),
            _ => Err(invalid("invalid_research_request")),
        },
    }
}

async fn authorize_write(app: &App, headers: &HeaderMap, namespace: &str) -> Result<auth::User> {
    if namespace == "1" {
        return auth::publisher(app, headers, Method::POST).await;
    }
    let actor = auth::actor(app, headers, &Method::POST)
        .await?
        .ok_or(LOGIN)?;
    authorize_namespace(&app.store, namespace, &actor.user.subject).await?;
    Ok(actor.user)
}

fn replay(saved: StoredVersion, candidate: &StoredVersion) -> Result<(StatusCode, Json<Value>)> {
    if saved.object_id != candidate.object_id
        || saved.version != candidate.version
        || saved.content != candidate.content
    {
        return Err(CONFLICT);
    }
    Ok((StatusCode::OK, Json(saved.view())))
}

async fn insert_version(app: &App, candidate: StoredVersion) -> Result<(StatusCode, Json<Value>)> {
    let versions = app.research.collection(app).await?;
    match versions.insert_one(&candidate).await {
        Ok(_) => Ok((StatusCode::CREATED, Json(candidate.view()))),
        Err(error) if duplicate(&error) => {
            match versions
                .find_one(doc! {"_id": &candidate.id})
                .max_time(MAX_TIME)
                .await?
            {
                Some(saved) => replay(saved, &candidate),
                None => Err(error.into()),
            }
        }
        Err(error) => Err(error.into()),
    }
}

async fn exact_version(app: &App, id: &str) -> Result<Option<StoredVersion>> {
    Ok(app
        .research
        .collection(app)
        .await?
        .find_one(doc! {"_id": id})
        .max_time(MAX_TIME)
        .await?)
}

async fn check_links(app: &App, content: &Content) -> Result<()> {
    for relation in &content.relations {
        if !published(app, &relation.id).await? {
            return Err(invalid("research_reference_unavailable"));
        }
    }
    Ok(())
}

#[utoipa::path(post, path = "/api/v1/admin/research", operation_id = "createResearchObject",
    request_body = Create,
    security(("BrowserSession"=[]), ("NyxIDProxy"=[], "NyxIDDelegation"=[]), ("NyxIDProxy"=[], "NyxIDForwardedBearer"=[])),
    responses((status = 201, description = "First immutable version"), (status = 200, description = "Exact retry"),
        (status = 400, description = "Invalid object or unresolved relation"), (status = 401, description = "Sign in required"),
        (status = 403, description = "Namespace authority required"), (status = 409, description = "Conflicting publication"),
        (status = 413, description = "Request exceeds 64 KiB"), (status = 503, description = "Publishing unavailable"))
)]
async fn create(
    State(app): State<App>,
    headers: HeaderMap,
    body: std::result::Result<Json<Create>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>)> {
    let Create {
        namespace,
        kind,
        reservation,
        content,
    } = read_json(body)?;
    if !matches!(kind.as_str(), "theory" | "work" | "formal")
        || ResearchId::parse(&format!("l4h:1:{namespace}:{kind}:1@1")).is_none()
        || reservation.is_empty()
        || reservation.len() > 128
        || !reservation
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(invalid("invalid_research_creation"));
    }
    let author = authorize_write(&app, &headers, &namespace).await?;
    content.validate("", &kind)?;
    let reservation = key_digest(json!(["research-object.v1", author.subject, reservation]));
    let base = allocate(&app.store, &namespace, &kind, &reservation).await?;
    let parsed = ResearchId::parse(&base).ok_or(BAD_RECORD)?;
    if parsed.version.is_some() || parsed.namespace != namespace || parsed.kind != kind {
        return Err(BAD_RECORD);
    }
    content.validate(&base, &kind)?;
    let candidate = StoredVersion::new(&base, "1", content)?;
    if let Some(saved) = exact_version(&app, &candidate.id).await? {
        return replay(saved, &candidate);
    }
    if kind == "formal" && portal_row(&app, &parsed).await?.is_some() {
        return Err(CONFLICT);
    }
    check_links(&app, &candidate.content).await?;
    insert_version(&app, candidate).await
}

#[utoipa::path(post, path = "/api/v1/admin/research/{id}/versions", operation_id = "publishResearchVersion",
    params(("id" = String, Path, description = "Stable object ID")),
    request_body = PublishVersion,
    security(("BrowserSession"=[]), ("NyxIDProxy"=[], "NyxIDDelegation"=[]), ("NyxIDProxy"=[], "NyxIDForwardedBearer"=[])),
    responses((status = 201, description = "Immutable successor"), (status = 200, description = "Exact retry"),
        (status = 400, description = "Invalid version or unresolved relation"), (status = 401, description = "Sign in required"),
        (status = 403, description = "Namespace authority required"), (status = 404, description = "Previous version unavailable"),
        (status = 409, description = "Another publication already occupies this version"),
        (status = 413, description = "Request exceeds 64 KiB"), (status = 503, description = "Publishing unavailable"))
)]
async fn publish_version(
    State(app): State<App>,
    Path(base): Path<String>,
    headers: HeaderMap,
    body: std::result::Result<Json<PublishVersion>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>)> {
    let id = ResearchId::parse(&base)
        .filter(|id| id.version.is_none() && id.kind != "claim")
        .ok_or(MISSING)?;
    let PublishVersion { previous, content } = read_json(body)?;
    authorize_write(&app, &headers, &id.namespace).await?;
    let old = ResearchId::parse(&previous)
        .filter(|old| object_id(old) == base)
        .and_then(|id| id.version)
        .ok_or_else(|| invalid("invalid_research_predecessor"))?;
    content.validate(&base, &id.kind)?;
    let next = successor(&old).ok_or_else(|| invalid("research_id_budget_exceeded"))?;
    let candidate = StoredVersion::new(&base, &next, content)?;
    if let Some(saved) = exact_version(&app, &candidate.id).await? {
        return replay(saved, &candidate);
    }
    let prior_claim = if let Some(prior) = exact_version(&app, &previous).await? {
        prior.content.formalizes().map(str::to_owned)
    } else if id.kind == "formal" && old == "1" {
        Some(portal_row(&app, &id).await?.ok_or(MISSING)?.claim)
    } else {
        return Err(MISSING);
    };
    if prior_claim.as_deref() != candidate.content.formalizes() {
        return Err(invalid("research_formal_claim_changed"));
    }
    check_links(&app, &candidate.content).await?;
    insert_version(&app, candidate).await
}

#[derive(Debug, Deserialize, Serialize)]
struct ClaimLink {
    #[serde(rename = "_id")]
    id: String,
    from: String,
    relation: Relation,
}

#[utoipa::path(post, path = "/api/v1/admin/research/{id}/relationships", operation_id = "relateResearchClaim",
    params(("id" = String, Path, description = "Stable claim ID")),
    request_body = Relation,
    security(("BrowserSession"=[]), ("NyxIDProxy"=[], "NyxIDDelegation"=[]), ("NyxIDProxy"=[], "NyxIDForwardedBearer"=[])),
    responses((status = 201, description = "Claim relationship stored"), (status = 200, description = "Exact retry"),
        (status = 400, description = "Invalid or unavailable destination"), (status = 401, description = "Sign in required"),
        (status = 403, description = "Namespace authority required"), (status = 404, description = "Claim unavailable"),
        (status = 409, description = "Relationship already registered with a different locator"),
        (status = 413, description = "Request exceeds 64 KiB"), (status = 503, description = "Publishing unavailable"))
)]
async fn relate_claim(
    State(app): State<App>,
    Path(from): Path<String>,
    headers: HeaderMap,
    body: std::result::Result<Json<Relation>, JsonRejection>,
) -> Result<StatusCode> {
    let source = ResearchId::parse(&from)
        .filter(|id| id.version.is_none() && id.kind == "claim")
        .ok_or(MISSING)?;
    authorize_write(&app, &headers, &source.namespace).await?;
    let relation = read_json(body)?;
    if !matches!(
        relation.kind,
        RelationKind::Supersedes | RelationKind::DependsOn
    ) {
        return Err(invalid("invalid_research_relation"));
    }
    validate_relation(&from, "claim", &relation)?;
    if portal_row(&app, &source).await?.is_none() {
        return Err(MISSING);
    }
    let id = key_digest(json!([from, relation.kind, relation.id]));
    let links = app.research.links(&app).await?;
    if !published(&app, &relation.id).await? {
        return Err(invalid("research_reference_unavailable"));
    }
    let row = ClaimLink { id, from, relation };
    match links.insert_one(&row).await {
        Ok(_) => Ok(StatusCode::CREATED),
        Err(error) if duplicate(&error) => {
            let saved = links
                .find_one(doc! {"_id": &row.id})
                .max_time(MAX_TIME)
                .await?;
            match saved {
                Some(saved) if saved.from == row.from && saved.relation == row.relation => {
                    Ok(StatusCode::OK)
                }
                Some(_) => Err(CONFLICT),
                None => Err(error.into()),
            }
        }
        Err(error) => Err(error.into()),
    }
}

struct Portal {
    claim: String,
    formal: String,
    row: Document,
}

fn visible_filter() -> Document {
    doc! {
        "$or": [{"visibility": {"$exists": false}}, {"visibility": "public"}],
        "withdrawn": {"$ne": true},
        "withdrawnAt": {"$exists": false}
    }
}

async fn portal_row(app: &App, id: &ResearchId) -> Result<Option<Portal>> {
    if !matches!(id.kind.as_str(), "claim" | "formal")
        || id.version.as_deref().is_some_and(|version| version != "1")
    {
        return Ok(None);
    }

    let base = object_id(id);
    let version = format!("{base}@1");
    let identity = if id.kind == "claim" {
        doc! {"researchId": &base}
    } else {
        doc! {"formalVersionId": &version}
    };
    let mut identities = vec![identity];
    // Integer conversion is confined to finding pre-protocol rows with no IDs.
    if id.namespace == "1" {
        if let Ok(number) = id.serial.parse::<i64>() {
            identities.push(doc! {
                "number": {"$eq": number, "$type": ["long", "int"]},
                "researchId": {"$exists": false}, "formalVersionId": {"$exists": false}
            });
        }
    }
    let Some(row) = app
        .store
        .db
        .collection::<Document>("proofProblems")
        .find_one(doc! {"stage": "ready", "$and": [{"$or": identities}, visible_filter()]})
        .projection(doc! {
            "_id": 0, "researchId": 1, "formalVersionId": 1, "number": 1,
            "frozen": 1, "title": 1, "statement": 1, "source": 1, "assumptions": 1,
            "leanStatement": 1, "leanInputKind": 1, "subjects": 1, "references": 1,
            "repository.id": 1, "repository.installationId": 1, "repository.url": 1,
            "target": 1, "sourceDelivery.identity": 1
        })
        .max_time(MAX_TIME)
        .await?
    else {
        return Ok(None);
    };
    let (claim, formal) = match (row.get("researchId"), row.get("formalVersionId")) {
        (Some(Bson::String(claim)), Some(Bson::String(formal))) => (claim.clone(), formal.clone()),
        (None, None) => (
            format!("l4h:1:1:claim:{}", id.serial),
            format!("l4h:1:1:formal:{}@1", id.serial),
        ),
        _ => return Err(BAD_RECORD),
    };
    let claim_id = ResearchId::parse(&claim)
        .filter(|id| id.kind == "claim" && id.version.is_none())
        .ok_or(BAD_RECORD)?;
    ResearchId::parse(&formal)
        .filter(|id| {
            id.kind == "formal"
                && id.version.as_deref() == Some("1")
                && id.namespace == claim_id.namespace
        })
        .ok_or(BAD_RECORD)?;
    if (id.kind == "claim" && claim != base) || (id.kind == "formal" && formal != version) {
        return Err(BAD_RECORD);
    }
    Ok(Some(Portal { claim, formal, row }))
}

async fn published(app: &App, value: &str) -> Result<bool> {
    let id = ResearchId::parse(value).ok_or(BAD_RECORD)?;
    if portal_row(app, &id).await?.is_some() {
        return Ok(true);
    }
    if id.kind == "claim" {
        return Ok(false);
    }
    let version = id
        .version
        .as_ref()
        .map_or_else(|| format!("{value}@1"), |_| value.to_owned());
    let mut filter = visible_filter();
    filter.insert("_id", version);
    let stored = app
        .research
        .collection(app)
        .await?
        .find_one(filter)
        .max_time(MAX_TIME)
        .await?;
    if let Some(stored) = stored {
        return visible_version(app, &stored).await;
    }
    Ok(false)
}

async fn visible_version(app: &App, version: &StoredVersion) -> Result<bool> {
    if let Some(claim) = version.content.formalizes() {
        let claim = ResearchId::parse(claim).ok_or(BAD_RECORD)?;
        return Ok(portal_row(app, &claim).await?.is_some());
    }
    Ok(true)
}

fn stored_str<'a>(row: &'a Document, key: &str) -> Result<&'a str> {
    row.get_str(key).map_err(|_| BAD_RECORD)
}

impl Portal {
    fn claim_view(&self) -> Result<Value> {
        let frozen = self.row.get_document("frozen").unwrap_or(&self.row);
        let evidence = frozen.get_document("sourceEvidence").ok();
        let source_identity = self
            .row
            .get_document("sourceDelivery")
            .ok()
            .and_then(|delivery| delivery.get_document("identity").ok());
        let mut content = json!({
            "title": stored_str(frozen, "title")?,
            "statement": stored_str(frozen, "statement")?,
            "assumptions": frozen.get_str("assumptions").unwrap_or_default(),
            "source": frozen.get_str("source").unwrap_or_default(),
        });
        if let Some(identity) = source_identity {
            let fields = [
                "producer",
                "workId",
                "sourceVersion",
                "claimId",
                "claimsRevision",
                "deliveryRevision",
            ];
            let public_identity = fields
                .into_iter()
                .filter_map(|key| {
                    identity
                        .get(key)
                        .map(|value| (key.to_owned(), value.clone()))
                })
                .collect::<Document>();
            content["sourceIdentity"] = json!(public_identity);
        }
        if let Some(evidence) = evidence {
            let fields = [
                "sourceUrl",
                "sourceRevision",
                "locator",
                "archiveSha256",
                "memberPath",
                "memberSha256",
                "proposalSha256",
                "auditSha256",
            ];
            let fixed = fields
                .into_iter()
                .filter_map(|key| {
                    evidence
                        .get(key)
                        .map(|value| (key.to_owned(), value.clone()))
                })
                .collect::<Document>();
            content["sourceEvidence"] = json!(fixed);
        }
        Ok(json!({
            "id": format!("{}@1", self.claim),
            "objectId": self.claim,
            "content": content,
            "formalVersionId": self.formal,
        }))
    }

    fn metadata(&self) -> Value {
        let references = self.row.get_array("references").ok().into_iter().flatten().filter_map(|reference| {
            let reference = reference.as_document()?;
            let citation = reference.get_str("citation").ok()?;
            let url = reference.get_str("url").ok().filter(|url| public_https(url));
            Some(json!({ "citation": citation, "url": url, "locator": reference.get_str("locator").ok() }))
        }).collect::<Vec<_>>();
        json!({
            "title": self.row.get_str("title").ok(),
            "subjects": self.row.get_array("subjects").map_or(&[][..], Vec::as_slice),
            "references": references
        })
    }

    async fn formal_view(&self, app: &App, query: &ReadQuery) -> Result<Value> {
        let repository = self
            .row
            .get_document("repository")
            .map_err(|_| BAD_RECORD)?;
        let target = self.row.get_document("target").map_err(|_| BAD_RECORD)?;
        let root = repository_url(stored_str(repository, "url")?).ok_or(BAD_RECORD)?;
        let baseline = stored_str(target, "baselineSha")?;
        if !sha(baseline) {
            return Err(BAD_RECORD);
        }
        let source_path = stored_str(target, "sourcePath")?;
        let source = github_link(
            &root,
            ["blob", baseline].into_iter().chain(source_path.split('/')),
        )?;
        let frozen = self.row.get_document("frozen").unwrap_or(&self.row);
        let repo_id = stored_str(repository, "id")?;
        let mut view = json!({
            "id": self.formal,
            "objectId": self.formal.split_once('@').ok_or(BAD_RECORD)?.0,
            "content": {
                "title": stored_str(frozen, "title")?,
                "leanStatement": stored_str(frozen, "leanStatement")?,
                "leanInputKind": frozen.get_str("leanInputKind").ok(),
                "relations": [{"kind": "formalizes", "id": self.claim}],
            },
            "verification": "portal",
            "target": {
                "id": stored_str(target, "id")?,
                "digest": stored_str(target, "digest")?,
                "kind": target.get_str("kind").ok(),
                "environment": target.get("environment"),
                "baselineSha": baseline,
                "sourceUrl": source,
                "repositoryId": repo_id,
            },
            "proofs": [], "negativeEvidence": [], "nextProofBefore": null, "nextNegativeBefore": null
        });
        if let Ok(installation) = repository.get_str("installationId") {
            let binding = proof_binding(
                installation,
                repo_id,
                stored_str(target, "id")?,
                stored_str(target, "digest")?,
                baseline,
            );
            let number = match self.row.get("number") {
                Some(Bson::Int64(value)) => Some(*value),
                Some(Bson::Int32(value)) => Some(i64::from(*value)),
                _ => None,
            };
            let binding = proofs::pinned_filter(binding, number, &self.claim, &self.formal);
            let proofs = app
                .store
                .proof_records()
                .await?
                .clone_with_type::<Document>();
            let negative = app.store.source_negative_records().await?;
            let mut negative_filter = positive_proofs(binding.clone());
            negative_filter
                .get_document_mut("$jsonSchema")
                .map_err(|_| BAD_RECORD)?
                .get_document_mut("properties")
                .map_err(|_| BAD_RECORD)?
                .insert("verdict", doc! {"enum": ["disproved", "source_conflict"]});
            let (proofs, negatives) = tokio::try_join!(
                evidence_page(
                    &proofs,
                    positive_proofs(binding),
                    &root,
                    &self.formal,
                    query.proof_before.as_deref()
                ),
                evidence_page(
                    negative,
                    negative_filter,
                    &root,
                    &self.formal,
                    query.negative_before.as_deref()
                )
            )?;
            view["proofs"] = json!(proofs.0);
            view["nextProofBefore"] = json!(proofs.1);
            view["negativeEvidence"] = json!(negatives.0);
            view["nextNegativeBefore"] = json!(negatives.1);
        }
        Ok(view)
    }
}

async fn evidence_page(
    collection: &Collection<Document>,
    mut filter: Document,
    root: &Url,
    formal: &str,
    before: Option<&str>,
) -> Result<(Vec<Value>, Option<String>)> {
    // ObjectId is only a page cursor. The verified commit and attempt identify the evidence.
    if let Some(before) = before {
        let id = bson::oid::ObjectId::parse_str(before)
            .map_err(|_| invalid("invalid_evidence_cursor"))?;
        filter.insert("_id", doc! {"$lt": id});
    }
    let mut records = collection
        .find(filter)
        .sort(doc! {"_id": -1})
        .limit(PAGE as i64 + 1)
        .projection(doc! {
            "verdict": 1, "proofSha": 1, "runId": 1, "runAttempt": 1, "runUrl": 1,
            "pullRequestNumber": 1, "author": 1, "receiptEvidence": 1
        })
        .max_time(MAX_TIME)
        .await?
        .try_collect::<Vec<_>>()
        .await?;
    let more = records.len() > PAGE;
    records.truncate(PAGE);
    let next = records
        .last()
        .filter(|_| more)
        .and_then(|record| record.get_object_id("_id").ok())
        .map(|id| id.to_hex());
    let entries = records.into_iter().map(|record| {
        let proof_sha = stored_str(&record, "proofSha")?;
        let commit = github_link(root, ["commit", proof_sha])?;
        let proof: proofs::ProofRecord = bson::deserialize_from_document(record.clone()).map_err(|_| BAD_RECORD)?;
        let pull_number = record.get_str("pullRequestNumber").ok();
        let pull_url = pull_number.map(|number| github_link(root, ["pull", number])).transpose()?;
        Ok(json!({
            "formalVersionId": formal,
            "verdict": stored_str(&record, "verdict")?,
            "proofSha": proof_sha,
            "commitUrl": commit,
            "runId": record.get_str("runId").ok(),
            "runAttempt": record.get("runAttempt").and_then(|value| match value {
                Bson::Int32(value) => Some(i64::from(*value)), Bson::Int64(value) => Some(*value), _ => None
            }),
            "runUrl": proof.run_url(root.as_str()),
            "pullRequestNumber": pull_number,
            "pullRequestUrl": pull_url,
            "author": record.get("author"),
            "receiptEvidence": record.get("receiptEvidence"),
        }))
    }).collect::<Result<Vec<_>>>()?;
    Ok((entries, next))
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReadQuery {
    before: Option<String>,
    proof_before: Option<String>,
    negative_before: Option<String>,
    related_after: Option<String>,
    claim_link_after: Option<String>,
}

async fn version_view(app: &App, mut stored: StoredVersion) -> Result<Value> {
    let mut visible = Vec::with_capacity(stored.content.relations.len());
    for relation in std::mem::take(&mut stored.content.relations) {
        if published(app, &relation.id).await? {
            visible.push(relation);
        }
    }
    stored.content.relations = visible;
    Ok(stored.view())
}

async fn related_versions(
    app: &App,
    cited: &str,
    after: Option<&str>,
) -> Result<(Vec<Value>, Option<String>)> {
    let mut filter = visible_filter();
    filter.insert("content.relations.id", cited);
    if let Some(after) = after {
        ResearchId::parse(after)
            .filter(|id| id.version.is_some())
            .ok_or_else(|| invalid("invalid_research_cursor"))?;
        filter.insert("_id", doc! {"$gt": after});
    }
    let mut rows = app
        .research
        .collection(app)
        .await?
        .find(filter)
        .sort(doc! {"_id": 1})
        .limit(PAGE as i64 + 1)
        .max_time(MAX_TIME)
        .await?
        .try_collect::<Vec<_>>()
        .await?;
    let more = rows.len() > PAGE;
    rows.truncate(PAGE);
    let next = rows.last().filter(|_| more).map(|row| row.id.to_owned());
    let mut entries = Vec::new();
    for row in rows {
        if visible_version(app, &row).await? {
            entries.extend(
                row.content
                    .relations
                    .iter()
                    .filter(|relation| relation.id == cited)
                    .map(|relation| json!({ "from": row.id, "relation": relation })),
            );
        }
    }
    Ok((entries, next))
}

async fn claim_links(
    app: &App,
    claim: &str,
    after: Option<&str>,
) -> Result<(Vec<Value>, Option<String>)> {
    let mut filter = doc! {"$or": [{"from": claim}, {"relation.id": claim}]};
    if let Some(after) = after {
        if !hex(after, 64) {
            return Err(invalid("invalid_research_cursor"));
        }
        filter.insert("_id", doc! {"$gt": after});
    }
    let mut rows = app
        .research
        .links(app)
        .await?
        .find(filter)
        .sort(doc! {"_id": 1})
        .limit(PAGE as i64 + 1)
        .max_time(MAX_TIME)
        .await?
        .try_collect::<Vec<_>>()
        .await?;
    let more = rows.len() > PAGE;
    rows.truncate(PAGE);
    let next = rows.last().filter(|_| more).map(|row| row.id.to_owned());
    let mut entries = Vec::new();
    for row in rows {
        let other = if row.from == claim {
            &row.relation.id
        } else {
            &row.from
        };
        if published(app, other).await? {
            entries.push(json!({ "from": row.from, "relation": row.relation }));
        }
    }
    Ok((entries, next))
}

async fn exact(
    app: &App,
    value: &str,
    id: &ResearchId,
    portal: Option<&Portal>,
    query: &ReadQuery,
) -> Result<Value> {
    if let Some(portal) = portal {
        return if id.kind == "claim" {
            portal.claim_view()
        } else {
            portal.formal_view(app, query).await
        };
    }
    let mut filter = visible_filter();
    filter.insert("_id", value);
    let row = app
        .research
        .collection(app)
        .await?
        .find_one(filter)
        .max_time(MAX_TIME)
        .await?
        .ok_or(MISSING)?;
    if !visible_version(app, &row).await? {
        return Err(MISSING);
    }
    version_view(app, row).await
}

async fn history(app: &App, base: &str, before: Option<&str>) -> Result<Vec<StoredVersion>> {
    let mut filter = visible_filter();
    filter.insert("objectId", base);
    if let Some(before) = before {
        if !decimal(before) || ResearchId::parse(&format!("{base}@{before}")).is_none() {
            return Err(invalid("invalid_research_cursor"));
        }
        filter = doc! {
            "$and": [filter, {"$or": [
                {"versionDigits": {"$lt": before.len() as i32}},
                {"versionDigits": before.len() as i32, "version": {"$lt": before}}
            ]}]
        };
    }
    Ok(app
        .research
        .collection(app)
        .await?
        .find(filter)
        .sort(doc! {"versionDigits": -1, "version": -1})
        .limit(PAGE as i64 + 1)
        .max_time(MAX_TIME)
        .await?
        .try_collect()
        .await?)
}

#[utoipa::path(get, path = "/api/v1/research/{id}", operation_id = "getResearchObject",
    params(("id" = String, Path, description = "Stable or exact research ID"),
        ("before" = Option<String>, Query, description = "Exclusive decimal version history cursor"),
        ("relatedAfter" = Option<String>, Query, description = "Exclusive related source version cursor"),
        ("claimLinkAfter" = Option<String>, Query, description = "Exclusive claim relationship cursor"),
        ("proofBefore" = Option<String>, Query, description = "Exclusive proof page cursor"),
        ("negativeBefore" = Option<String>, Query, description = "Exclusive negative evidence page cursor")),
    responses((status = 200, description = "Object and version history, or exact frozen version"),
        (status = 400, description = "Invalid cursor"), (status = 404, description = "Object or version unavailable"),
        (status = 503, description = "Research catalog unavailable"))
)]
async fn read(
    State(app): State<App>,
    Path(value): Path<String>,
    query: std::result::Result<Query<ReadQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Json<Value>> {
    let Query(query) = query.map_err(|_| invalid("invalid_research_query"))?;
    let id = ResearchId::parse(&value).ok_or(MISSING)?;
    let portal = portal_row(&app, &id).await?;
    if id.version.is_some() {
        let mut result = exact(&app, &value, &id, portal.as_ref(), &query).await?;
        let (related, next) =
            related_versions(&app, &value, query.related_after.as_deref()).await?;
        result["related"] = json!(related);
        result["nextRelatedAfter"] = json!(next);
        return Ok(Json(result));
    }

    let latest = if id.kind == "claim" {
        Vec::new()
    } else {
        history(&app, &value, None).await?
    };
    let mut current = None;
    let mut latest = latest.into_iter();
    if let Some(row) = latest.next() {
        if !visible_version(&app, &row).await? {
            return Err(MISSING);
        }
        current = Some(version_view(&app, row).await?);
    }
    let mut versions = if let Some(before) = query.before.as_deref() {
        history(&app, &value, Some(before))
            .await?
            .into_iter()
            .map(|row| (row.id, row.version))
            .collect::<Vec<_>>()
    } else {
        current
            .as_ref()
            .and_then(|current| current["id"].as_str())
            .into_iter()
            .filter_map(|id| {
                id.split_once('@')
                    .map(|(_, version)| (id.to_owned(), version.to_owned()))
            })
            .chain(latest.map(|row| (row.id, row.version)))
            .collect::<Vec<_>>()
    };
    if let Some(portal) = portal.as_ref() {
        let version = if id.kind == "claim" {
            format!("{value}@1")
        } else {
            portal.formal.clone()
        };
        if query.before.as_deref() != Some("1") && !versions.iter().any(|(id, _)| *id == version) {
            versions.push((version, "1".into()));
        }
        if current.is_none() {
            current = Some(exact(&app, &value, &id, Some(portal), &query).await?);
        }
    }
    let current = current.ok_or(MISSING)?;
    let more = versions.len() > PAGE;
    versions.truncate(PAGE);
    let next = versions.last().filter(|_| more).map(|(_, version)| version);
    let (related, next_related) =
        related_versions(&app, &value, query.related_after.as_deref()).await?;
    let mut result = json!({
        "id": value,
        "kind": id.kind,
        "currentVersionId": current["id"],
        "current": current,
        "versions": versions.iter().map(|(id, _)| id).collect::<Vec<_>>(),
        "nextBefore": next,
        "related": related,
        "nextRelatedAfter": next_related,
    });
    if let Some(portal) = portal.as_ref().filter(|_| id.kind == "claim") {
        let (links, next_links) =
            claim_links(&app, &value, query.claim_link_after.as_deref()).await?;
        result["claimLinks"] = json!(links);
        result["nextClaimLinkAfter"] = json!(next_links);
        result["metadata"] = portal.metadata();
        result["formalVersionId"] = json!(portal.formal);
    }
    Ok(Json(result))
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(read, create, publish_version, relate_claim),
    components(schemas(
        Create,
        PublishVersion,
        Content,
        Relation,
        RelationKind,
        Citation,
        FormalSource
    ))
)]
pub(crate) struct ResearchCatalog;

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/v1/research/{id}", get(read))
        .route("/api/v1/admin/research", post(create))
        .route(
            "/api/v1/admin/research/{id}/versions",
            post(publish_version),
        )
        .route(
            "/api/v1/admin/research/{id}/relationships",
            post(relate_claim),
        )
        .layer(DefaultBodyLimit::max(MAX_BODY))
}
