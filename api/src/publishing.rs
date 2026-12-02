use super::*;
use crate::research_ids::{self, ResearchId, ROOT};
use axum::{
    extract::{rejection::JsonRejection, DefaultBodyLimit, Path, Query},
    http::Method,
};
use futures_util::TryStreamExt;
use mongodb::{
    bson::{self, doc, oid::ObjectId, DateTime, Document},
    options::ReturnDocument,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

const PAGE_SIZE: usize = 20;
const BAD_DATA: ApiError = ApiError(StatusCode::INTERNAL_SERVER_ERROR, "invalid_problem_data");
const REVISION_CONFLICT: ApiError = ApiError(StatusCode::CONFLICT, "problem_revision_conflict");
const NOT_PUBLISHED: ApiError = ApiError(StatusCode::CONFLICT, "problem_not_published");
pub(crate) const MAX_SUBJECT_BYTES: usize = 192;

pub fn routes() -> Router<App> {
    Router::new()
        .route(
            "/api/v1/source-deliveries/{key}",
            get(read_source).put(accept_source),
        )
        .route(
            "/api/v1/source-deliveries/{key}/recover",
            post(recover_source),
        )
        .route("/api/v1/admin/problems", get(list).post(create))
        .route("/api/v1/admin/problems/{id}", get(read).put(save))
        .route("/api/v1/admin/problems/{id}/publish", post(publish))
        .route("/api/v1/admin/problems/{id}/recover", post(recover))
        .route(
            "/api/v1/admin/problems/{id}/metadata",
            axum::routing::patch(edit_metadata),
        )
        .route(
            "/api/v1/admin/research-namespaces/{parent}/children",
            post(create_namespace),
        )
        .route(
            "/api/v1/admin/research-namespaces/{namespace}/revoke",
            post(revoke_namespace),
        )
        .layer(DefaultBodyLimit::max(256 * 1024))
}

type Body<T> = std::result::Result<Json<T>, JsonRejection>;
fn input<T>(body: Body<T>) -> Result<T> {
    body.map(|Json(value)| value)
        .map_err(|error| match error.status() {
            StatusCode::UNSUPPORTED_MEDIA_TYPE => ApiError(error.status(), "expected_json"),
            StatusCode::PAYLOAD_TOO_LARGE => ApiError(error.status(), "input_too_large"),
            _ => invalid("invalid_problem_input"),
        })
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Reference {
    citation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    locator: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct Content {
    title: String,
    statement: String,
    source: String,
    assumptions: String,
    lean_statement: String,
    lean_input_kind: LeanInputKind,
    subjects: Vec<String>,
    references: Vec<Reference>,
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LeanInputKind {
    #[default]
    File,
    Proposition,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Frozen {
    pub title: String,
    pub statement: String,
    pub source: String,
    pub assumptions: String,
    pub lean_statement: String,
    #[serde(default)]
    pub lean_input_kind: LeanInputKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_evidence: Option<SourceEvidence>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftEdit {
    revision: i64,
    content: Content,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MetadataEdit {
    #[serde(skip_serializing)]
    revision: i64,
    title: String,
    subjects: Vec<String>,
    references: Vec<Reference>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Publish {
    revision: i64,
    namespace: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NamespaceGrant {
    request_id: String,
    subject: String,
}

async fn namespace_actor(a: &App, h: &HeaderMap, namespace: &str) -> Result<String> {
    if namespace == ROOT {
        return Ok(auth::publisher(a, h, Method::POST).await?.subject);
    }
    Ok(auth::actor(a, h, &Method::POST)
        .await?
        .ok_or(LOGIN)?
        .user
        .subject)
}

async fn create_namespace(
    State(a): State<App>,
    h: HeaderMap,
    Path(parent): Path<String>,
    body: Body<NamespaceGrant>,
) -> Result<Json<Value>> {
    let actor = namespace_actor(&a, &h, &parent).await?;
    let grant = input(body)?;
    let namespace =
        research_ids::grant_child(&a.store, &parent, &actor, &grant.request_id, &grant.subject)
            .await?;
    Ok(Json(json!({"namespace": namespace})))
}

async fn revoke_namespace(
    State(a): State<App>,
    h: HeaderMap,
    Path(namespace): Path<String>,
) -> Result<StatusCode> {
    let (parent, _) = namespace.rsplit_once('.').ok_or(MISSING)?;
    let actor = namespace_actor(&a, &h, parent).await?;
    research_ids::revoke_child(&a.store, &namespace, &actor).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn validate_text(text: &str, max: usize) -> Result<()> {
    if text.len() > max
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(invalid("invalid_problem_input"));
    }
    Ok(())
}

fn normalize_metadata(
    title: &mut String,
    subjects: &mut Vec<String>,
    references: &mut [Reference],
) -> Result<()> {
    validate_text(title, 320)?;
    *title = title.trim().to_owned();
    if subjects.len() > 32 || references.len() > 32 {
        return Err(invalid("too_many_subjects_or_references"));
    }
    let mut seen = std::collections::HashSet::new();
    for subject in subjects.iter_mut() {
        *subject = subject.trim().to_owned();
        validate_text(subject, MAX_SUBJECT_BYTES)?;
        if subject.is_empty() || subject.chars().any(char::is_control) {
            return Err(invalid("invalid_subject"));
        }
    }
    subjects.retain(|subject| seen.insert(subject.clone()));
    for reference in references {
        reference.citation = reference.citation.trim().to_owned();
        validate_text(&reference.citation, 2048)?;
        if reference.citation.is_empty() {
            return Err(invalid("reference_citation_required"));
        }
        if let Some(locator) = &mut reference.locator {
            *locator = locator.trim().to_owned();
            validate_text(locator, 512)?;
        }
        reference.locator = reference.locator.take().filter(|text| !text.is_empty());
        if let Some(link) = &mut reference.url {
            *link = link.trim().to_owned();
            validate_text(link, 2048)?;
            if !link.is_empty() {
                let url = url::Url::parse(link).map_err(|_| invalid("invalid_reference_url"))?;
                if !matches!(url.scheme(), "http" | "https")
                    || url.host_str().is_none()
                    || !url.username().is_empty()
                    || url.password().is_some()
                    || link.chars().any(char::is_whitespace)
                {
                    return Err(invalid("invalid_reference_url"));
                }
            }
        }
        reference.url = reference.url.take().filter(|text| !text.is_empty());
    }
    Ok(())
}

impl Content {
    fn normalized(mut self) -> Result<Self> {
        normalize_metadata(&mut self.title, &mut self.subjects, &mut self.references)?;
        validate_text(&self.statement, 32 * 1024)?;
        validate_text(&self.source, 8192)?;
        validate_text(&self.assumptions, 32 * 1024)?;
        validate_text(&self.lean_statement, 64 * 1024)?;
        Ok(self)
    }

    fn frozen(self) -> Result<Document> {
        if self.title.is_empty()
            || self.statement.trim().is_empty()
            || self.lean_statement.trim().is_empty()
        {
            return Err(invalid("incomplete_problem"));
        }
        document(&Frozen {
            title: self.title,
            statement: self.statement,
            source: self.source,
            assumptions: self.assumptions,
            lean_statement: self.lean_statement,
            lean_input_kind: self.lean_input_kind,
            source_evidence: None,
        })
    }
}

fn document<T: Serialize>(value: &T) -> Result<Document> {
    bson::serialize_to_document(value).map_err(|_| BAD_DATA)
}

fn from_fields<T: DeserializeOwned>(row: &Document, fields: &[&str]) -> Result<T> {
    let data: Document = fields
        .iter()
        .filter_map(|key| row.get(*key).map(|value| (key.to_string(), value.clone())))
        .collect();
    bson::deserialize_from_document(data).map_err(|_| BAD_DATA)
}

fn content(row: &Document) -> Result<Content> {
    from_fields(
        row,
        &[
            "title",
            "statement",
            "source",
            "assumptions",
            "leanStatement",
            "leanInputKind",
            "subjects",
            "references",
        ],
    )
}

fn number(row: &Document) -> Option<i64> {
    row.get_i64("number").ok().filter(|n| *n > 0)
}

fn publication_ids(row: &Document) -> Result<(Option<String>, Option<String>)> {
    if row.contains_key("researchId") || row.contains_key("formalVersionId") {
        return Ok((
            Some(row.get_str("researchId").map_err(|_| BAD_DATA)?.into()),
            Some(row.get_str("formalVersionId").map_err(|_| BAD_DATA)?.into()),
        ));
    }
    Ok(number(row).map_or((None, None), |number| {
        let (claim, formal) = research_ids::legacy_ids(number);
        (Some(claim), Some(formal))
    }))
}

fn summary(row: &Document) -> Result<Value> {
    let (research_id, formal_version_id) = publication_ids(row)?;
    Ok(json!({
        "id": row.get_object_id("_id").map_err(|_| BAD_DATA)?.to_hex(),
        "revision": row.get_i64("revision").unwrap_or(0),
        "number": number(row).map(|n| format!("L4H-{n:06}")),
        "researchId": research_id,
        "formalVersionId": formal_version_id,
        "stage": row.get_str("stage").map_err(|_| BAD_DATA)?,
        "title": row.get_str("title").unwrap_or_default(),
    }))
}

fn view(row: Document) -> Result<Json<Value>> {
    let mut value = summary(&row)?;
    value["content"] = serde_json::to_value(content(&row)?).map_err(|_| BAD_DATA)?;
    value["publishedRevision"] = json!(row.get_i64("publishedRevision").ok());
    value["provisioning"] = row
        .get_document("provisioning")
        .ok()
        .map_or(Value::Null, |progress| {
            let error = progress.get_document("error").ok();
            json!({
                "step": progress.get_str("step").ok(),
                "errorCode": error.and_then(|error| error.get_str("code").ok()),
                "httpStatus": error.and_then(|error| error.get_i32("httpStatus").ok()),
                "requestId": error.and_then(|error| error.get_str("requestId").ok()),
            })
        });
    value["repository"] = row
        .get_document("repository")
        .ok()
        .map_or(Value::Null, |repo| {
            let root = repo.get_str("url").ok().and_then(problems::repository_url);
            let publication_url = root.as_ref().and_then(|root| {
                provisioning::publication_url(root, repo.get_str("publicationCommitSha").ok()?)
            });
            json!({
                "id": repo.get_str("id").ok(),
                "url": root.map(String::from),
                "defaultBranch": repo.get_str("defaultBranch").ok(),
                "initialCommitSha": repo.get_str("initialCommitSha").ok(),
                "publicationUrl": publication_url,
            })
        });
    Ok(Json(value))
}

fn parse_id(id: &str) -> Result<ObjectId> {
    ObjectId::parse_str(id).map_err(|_| MISSING)
}

fn revision_filter(id: ObjectId, revision: i64) -> Result<Document> {
    if !(0..9_007_199_254_740_991).contains(&revision) {
        return Err(invalid("invalid_problem_revision"));
    }
    let mut filter = doc! {"_id": id, "revision": revision};
    if revision == 0 {
        filter.remove("revision");
        filter.insert(
            "$or",
            [
                doc! {"revision": 0_i64},
                doc! {"revision": {"$exists": false}},
            ],
        );
    }
    Ok(filter)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    before: Option<String>,
}

async fn list(State(a): State<App>, h: HeaderMap, Query(q): Query<Page>) -> Result<Json<Value>> {
    auth::publisher(&a, &h, Method::GET).await?;
    let filter = match q.before {
        Some(id) => doc! {"_id": {"$lt": parse_id(&id)?}},
        None => doc! {},
    };
    let rows: Vec<_> = a
        .store
        .problems()
        .await?
        .find(filter)
        .projection(doc! {"revision": 1, "number": 1, "stage": 1, "title": 1,
        "researchId": 1, "formalVersionId": 1})
        .sort(doc! {"_id": -1})
        .limit((PAGE_SIZE + 1) as i64)
        .await?
        .try_collect()
        .await?;
    let results: Vec<_> = rows
        .iter()
        .take(PAGE_SIZE)
        .map(summary)
        .collect::<Result<_>>()?;
    let next = (rows.len() > PAGE_SIZE).then(|| &results[PAGE_SIZE - 1]["id"]);
    Ok(Json(json!({"problems": results, "nextCursor": next})))
}

async fn create(State(a): State<App>, h: HeaderMap, body: Body<Content>) -> Result<Response> {
    auth::publisher(&a, &h, Method::POST).await?;
    let mut row = document(&input(body)?.normalized()?)?;
    row.extend(doc! {"_id": ObjectId::new(), "revision": 1_i64, "stage": "draft"});
    a.store.problems().await?.insert_one(&row).await?;
    Ok((StatusCode::CREATED, view(row)?).into_response())
}

async fn load(a: &App, id: ObjectId) -> Result<Document> {
    a.store
        .problems()
        .await?
        .find_one(doc! {"_id": id})
        .await?
        .ok_or(MISSING)
}

async fn read(State(a): State<App>, h: HeaderMap, Path(id): Path<String>) -> Result<Json<Value>> {
    auth::publisher(&a, &h, Method::GET).await?;
    view(load(&a, parse_id(&id)?).await?)
}

async fn edit(a: &App, filter: Document, fields: Document, id: ObjectId) -> Result<Json<Value>> {
    let updated = a
        .store
        .problems()
        .await?
        .find_one_and_update(filter, doc! {"$set": fields, "$inc": {"revision": 1_i64}})
        .return_document(ReturnDocument::After)
        .await?;
    if let Some(row) = updated {
        return view(row);
    }
    load(a, id).await?;
    Err(REVISION_CONFLICT)
}

async fn save(
    State(a): State<App>,
    h: HeaderMap,
    Path(id): Path<String>,
    body: Body<DraftEdit>,
) -> Result<Json<Value>> {
    auth::publisher(&a, &h, Method::PUT).await?;
    let input = input(body)?;
    let id = parse_id(&id)?;
    let mut filter = revision_filter(id, input.revision)?;
    filter.extend(
        doc! {"stage": "draft", "number": {"$exists": false}, "researchId": {"$exists": false}},
    );
    edit(&a, filter, document(&input.content.normalized()?)?, id).await
}

async fn edit_metadata(
    State(a): State<App>,
    h: HeaderMap,
    Path(id): Path<String>,
    body: Body<MetadataEdit>,
) -> Result<Json<Value>> {
    auth::publisher(&a, &h, Method::PATCH).await?;
    let mut input = input(body)?;
    let id = parse_id(&id)?;
    let mut filter = revision_filter(id, input.revision)?;
    filter.insert(
        "stage",
        doc! {"$in": ["queued", "provisioning", "ready", "failed"]},
    );
    filter.insert(
        "$and",
        [doc! {"$or": [
            doc! {"number": {"$type": "long", "$gt": 0_i64}},
            doc! {"researchId": {"$type": "string"}},
        ]}],
    );
    normalize_metadata(&mut input.title, &mut input.subjects, &mut input.references)?;
    if input.title.is_empty() {
        return Err(invalid("incomplete_problem"));
    }
    edit(&a, filter, document(&input)?, id).await
}

fn published(row: &Document, revision: i64) -> bool {
    row.get_i64("publishedRevision").ok() == Some(revision)
        && (row.get_str("researchId").is_ok() || number(row).is_some())
}

async fn publication_fields(
    store: &store::Store,
    namespace: &str,
    subject: &str,
    request: &str,
) -> Result<Document> {
    research_ids::authorize_namespace(store, namespace, subject).await?;
    research_ids::bind_publication(store, namespace, request).await?;
    let research_id = research_ids::allocate(store, namespace, "claim", request).await?;
    let formal = research_ids::allocate(store, namespace, "formal", request).await?;
    let mut fields = doc! {"researchId": &research_id, "formalVersionId": format!("{formal}@1")};
    let claim = ResearchId::parse(&research_id).ok_or(BAD_DATA)?;
    if claim.namespace == ROOT && claim.kind == "claim" {
        if let Ok(number) = claim.serial.parse::<i64>() {
            fields.insert("number", number);
        }
    }
    Ok(fields)
}

async fn publish(
    State(a): State<App>,
    h: HeaderMap,
    Path(id): Path<String>,
    body: Body<Publish>,
) -> Result<Response> {
    let publisher = auth::publisher(&a, &h, Method::POST).await?;
    let id = parse_id(&id)?;
    let request = input(body)?;
    let revision = request.revision;
    let mut filter = revision_filter(id, revision)?;
    let row = load(&a, id).await?;
    if published(&row, revision) {
        return Ok(view(row)?.into_response());
    }
    if row.get_str("stage").ok() != Some("draft")
        || row.contains_key("number")
        || row.contains_key("researchId")
        || row.get_i64("revision").unwrap_or(0) != revision
    {
        return Err(REVISION_CONFLICT);
    }
    let frozen = content(&row)?.frozen()?;
    let allocation = publication_fields(
        &a.store,
        request.namespace.as_deref().unwrap_or(ROOT),
        &publisher.subject,
        &format!("draft:{id}"),
    )
    .await;
    let mut publication = match allocation {
        Ok(fields) => fields,
        Err(error) => {
            let row = load(&a, id).await?;
            if published(&row, revision) {
                return Ok(view(row)?.into_response());
            }
            return Err(error);
        }
    };
    filter.extend(
        doc! {"stage": "draft", "number": {"$exists": false}, "researchId": {"$exists": false}},
    );
    publication.extend(doc! {
        "stage": "queued", "publishedRevision": revision,
        "frozen": frozen, "publishedAt": DateTime::now(), "publishedBy": publisher.subject,
    });
    let updated = a
        .store
        .problems()
        .await?
        .find_one_and_update(filter, doc! {"$set": publication})
        .return_document(ReturnDocument::After)
        .await?;
    if let Some(row) = updated {
        return provision(&a, id, row).await;
    }
    let row = load(&a, id).await?;
    if published(&row, revision) {
        Ok(view(row)?.into_response())
    } else {
        Err(REVISION_CONFLICT)
    }
}

async fn recover(State(a): State<App>, h: HeaderMap, Path(id): Path<String>) -> Result<Response> {
    auth::publisher(&a, &h, Method::POST).await?;
    let id = parse_id(&id)?;
    let row = load(&a, id).await?;
    if row.get_i64("publishedRevision").is_err()
        || (row.get_str("researchId").is_err() && number(&row).is_none())
    {
        return Err(NOT_PUBLISHED);
    }
    match row.get_str("stage").map_err(|_| BAD_DATA)? {
        "ready" => Ok(view(row)?.into_response()),
        "queued" | "provisioning" | "failed" if row.get_document("frozen").is_ok() => {
            provision(&a, id, row).await
        }
        _ => Err(NOT_PUBLISHED),
    }
}

async fn provision(a: &App, id: ObjectId, last_saved: Document) -> Result<Response> {
    use provisioning::ResumeError;

    let attempt = a.problem_provisioner.resume(id).await;
    let current = load(a, id).await;
    match (attempt, current) {
        (_, Err(error)) if error.0 == StatusCode::NOT_FOUND => Err(error),
        (Ok(_) | Err(ResumeError::Changed), Ok(row)) => Ok(view(row)?.into_response()),
        (Err(ResumeError::NotPublished), Ok(row)) if row.get_str("stage").ok() == Some("ready") => {
            Ok(view(row)?.into_response())
        }
        (_, current) => {
            let mut problem = view(current.unwrap_or(last_saved))?.0;
            problem["error"] = json!("provisioning_unavailable");
            Ok((StatusCode::SERVICE_UNAVAILABLE, Json(problem)).into_response())
        }
    }
}

pub(crate) const DELIVERY_SCHEMA: &str = "mathesis.source-delivery.v1";
const DELIVERY_CONFLICT: ApiError = ApiError(StatusCode::CONFLICT, "source_delivery_conflict");

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SourceIdentity {
    producer: String,
    work_id: String,
    source_version: String,
    claims_revision: Option<String>,
    claim_id: String,
    delivery_revision: u32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SourceEvidence {
    source_url: String,
    archive_sha256: String,
    member_path: String,
    pub member_sha256: String,
    source_revision: String,
    pub locator: String,
    licence: String,
    pub authors: Vec<String>,
    proposal_sha256: String,
    audit_sha256: String,
    target_id: String,
    pub target_kind: String,
    target_digest: String,
    checker_revision: String,
    pub environment: Value,
    pub environment_files: std::collections::BTreeMap<String, String>,
    provenance: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SourceDelivery {
    schema: String,
    identity: SourceIdentity,
    content: Content,
    source_evidence: SourceEvidence,
    namespace: Option<String>,
}

fn sha256(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn hex_digest(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl SourceIdentity {
    fn key(&self) -> Result<String> {
        if ![
            &self.producer,
            &self.work_id,
            &self.source_version,
            &self.claim_id,
        ]
        .into_iter()
        .all(|s| identity::ident(s))
            || self
                .claims_revision
                .as_ref()
                .is_some_and(|s| !identity::ident(s))
            || self.delivery_revision == 0
        {
            return Err(invalid("invalid_source_identity"));
        }
        let identity = json!([
            DELIVERY_SCHEMA,
            self.producer,
            self.work_id,
            self.source_version,
            self.claims_revision,
            self.claim_id,
            self.delivery_revision
        ]);
        Ok(sha256(identity.to_string().as_bytes()))
    }
}

impl SourceEvidence {
    fn validate(&self, content: &Content) -> Result<()> {
        let url =
            url::Url::parse(&self.source_url).map_err(|_| invalid("invalid_source_evidence"))?;
        if url.scheme() != "https"
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || self.member_path.is_empty()
            || self.locator.is_empty()
            || self.licence.is_empty()
            || self.authors.is_empty()
            || self.authors.iter().any(|s| s.trim().is_empty())
            || !identity::ident(&self.source_revision)
            || !identity::ident(&self.target_id)
            || !matches!(
                self.target_kind.as_str(),
                "written-result" | "open-question"
            )
            || !hex_digest(&self.checker_revision, 40)
            || ![
                &self.archive_sha256,
                &self.member_sha256,
                &self.proposal_sha256,
                &self.audit_sha256,
                &self.target_digest,
            ]
            .into_iter()
            .all(|s| hex_digest(s, 64))
            || self.target_digest != sha256(content.lean_statement.as_bytes())
            || !matches!(content.lean_input_kind, LeanInputKind::File)
            || !self.environment.is_object()
            || !self.provenance.is_object()
            || self.environment_files.len() != 3
            || !["lean-toolchain", "lakefile.toml", "lake-manifest.json"]
                .into_iter()
                .all(|file| {
                    self.environment_files
                        .get(file)
                        .is_some_and(|digest| hex_digest(digest, 64))
                })
        {
            return Err(invalid("invalid_source_evidence"));
        }
        Ok(())
    }
}

pub(crate) fn source_publishers(
    env: &Settings,
) -> std::result::Result<HashMap<String, String>, Box<dyn Error>> {
    let Some(raw) = env.get("L4H_SOURCE_PUBLISHERS") else {
        return Ok(HashMap::new());
    };
    let publishers: HashMap<String, String> = serde_json::from_str(raw)?;
    if publishers
        .iter()
        .any(|(producer, subject)| !identity::ident(producer) || !identity::ident(subject))
    {
        return Err("invalid L4H_SOURCE_PUBLISHERS".into());
    }
    Ok(publishers)
}

async fn source_publisher(a: &App, h: &HeaderMap) -> Result<String> {
    if a.source_publishers.is_empty() {
        return Err(DENIED);
    }
    let claims = a.identity.verify(&a.http, h).await?;
    let subject = claims["sub"].as_str().ok_or(identity::BAD)?;
    if !a.source_publishers.values().any(|v| v == subject) {
        return Err(DENIED);
    }
    Ok(subject.to_owned())
}

fn authorize_producer(a: &App, producer: &str, subject: &str) -> Result<()> {
    if a.source_publishers
        .get(producer)
        .is_some_and(|v| v == subject)
    {
        Ok(())
    } else {
        Err(DENIED)
    }
}

async fn source_row(a: &App, key: &str) -> Result<Document> {
    if !hex_digest(key, 64) {
        return Err(MISSING);
    }
    a.store
        .problems()
        .await?
        .find_one(doc! {"sourceDelivery.externalKey": key})
        .await?
        .ok_or(MISSING)
}

async fn source_view(a: &App, row: Document) -> Result<Json<Value>> {
    let delivery = row.get_document("sourceDelivery").map_err(|_| BAD_DATA)?;
    let mut receipt = json!({
        "externalKey": delivery.get_str("externalKey").map_err(|_| BAD_DATA)?,
        "requestDigest": delivery.get_str("requestDigest").map_err(|_| BAD_DATA)?,
        "identity": delivery.get_document("identity").map_err(|_| BAD_DATA)?,
    });
    let target = row.get_document("target").ok();
    let mut results = Vec::new();
    if let (Some(target), Ok(repository)) = (target, row.get_document("repository")) {
        let field = |doc: &Document, field: &str| {
            doc.get_str(field).map(str::to_owned).map_err(|_| BAD_DATA)
        };
        let binding = proofs::proof_binding(
            &field(repository, "installationId")?,
            &field(repository, "id")?,
            &field(target, "id")?,
            &field(target, "digest")?,
            &field(target, "baselineSha")?,
        );
        let (claim, formal) = publication_ids(&row)?;
        let binding = proofs::pinned_filter(
            binding,
            number(&row),
            &claim.ok_or(BAD_DATA)?,
            &formal.ok_or(BAD_DATA)?,
        );
        for verdict in ["proved", "disproved", "source_conflict"] {
            let mut filter = binding.clone();
            filter.insert("verdict", verdict);
            let collection = if verdict == "proved" {
                a.store.db.collection::<Document>("proofRecords")
            } else {
                a.store.source_negative_records().await?.clone()
            };
            if let Some(record) = collection
                .find_one(filter)
                .sort(doc! {"_id": 1})
                .projection(doc! {"_id": 0, "authorRetryAt": 0})
                .await?
            {
                results.push(record);
            }
        }
    }
    receipt["results"] = json!(results);
    let target = target.map_or(Value::Null, |target| json!(target));
    receipt["problem"] = view(row)?.0;
    receipt["problem"]["target"] = target;
    Ok(Json(receipt))
}

fn check_source_row(a: &App, row: &Document, subject: &str) -> Result<()> {
    let producer = row
        .get_document("sourceDelivery")
        .and_then(|d| d.get_document("identity"))
        .and_then(|d| d.get_str("producer"))
        .map_err(|_| BAD_DATA)?;
    authorize_producer(a, producer, subject)
}

async fn replay_source(a: &App, row: Document, request_digest: &str) -> Result<Response> {
    if row
        .get_document("sourceDelivery")
        .and_then(|d| d.get_str("requestDigest"))
        .ok()
        != Some(request_digest)
    {
        return Err(DELIVERY_CONFLICT);
    }
    Ok(source_view(a, row).await?.into_response())
}

async fn accept_source(
    State(a): State<App>,
    h: HeaderMap,
    Path(key): Path<String>,
    body: axum::body::Bytes,
) -> Result<Response> {
    let subject = source_publisher(&a, &h).await?;
    if h.get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_none_or(|v| v.split(';').next().map(str::trim) != Some("application/json"))
    {
        return Err(ApiError(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "expected_json",
        ));
    }
    let request = input(Json::<SourceDelivery>::from_bytes(&body))?;
    authorize_producer(&a, &request.identity.producer, &subject)?;
    if request.schema != DELIVERY_SCHEMA || request.identity.key()? != key {
        return Err(invalid("invalid_source_key"));
    }
    let request_digest = sha256(&body);
    match source_row(&a, &key).await {
        Ok(row) => return replay_source(&a, row, &request_digest).await,
        Err(error) if error.0 == StatusCode::NOT_FOUND => {}
        Err(error) => return Err(error),
    }
    let content = request.content.normalized()?;
    request.source_evidence.validate(&content)?;
    let mut row = document(&content)?;
    let mut frozen = content.frozen()?;
    frozen.insert("sourceEvidence", document(&request.source_evidence)?);
    let allocation = publication_fields(
        &a.store,
        request.namespace.as_deref().unwrap_or(ROOT),
        &subject,
        &format!("source:{key}"),
    )
    .await;
    match allocation {
        Ok(fields) => row.extend(fields),
        Err(error) => {
            return match source_row(&a, &key).await {
                Ok(existing) => replay_source(&a, existing, &request_digest).await,
                Err(_) => Err(error),
            };
        }
    }
    row.extend(doc! {
        "_id": ObjectId::new(), "revision": 1_i64, "stage": "queued",
        "publishedRevision": 1_i64, "frozen": frozen, "publishedAt": DateTime::now(), "publishedBy": subject,
        "sourceDelivery": {"externalKey": &key, "requestDigest": &request_digest,
            "identity": document(&request.identity)?, "requestBody": std::str::from_utf8(&body).map_err(|_| invalid("invalid_source_delivery"))?},
    });
    // The unique external identity and frozen publication are committed atomically.
    match a.store.problems().await?.insert_one(&row).await {
        Ok(_) => Ok((StatusCode::ACCEPTED, source_view(&a, row).await?).into_response()),
        Err(error) => match source_row(&a, &key).await {
            Ok(existing) => replay_source(&a, existing, &request_digest).await,
            Err(_) => Err(error.into()),
        },
    }
}

async fn read_source(
    State(a): State<App>,
    h: HeaderMap,
    Path(key): Path<String>,
) -> Result<Json<Value>> {
    let subject = source_publisher(&a, &h).await?;
    let row = source_row(&a, &key).await?;
    check_source_row(&a, &row, &subject)?;
    source_view(&a, row).await
}

async fn recover_source(
    State(a): State<App>,
    h: HeaderMap,
    Path(key): Path<String>,
) -> Result<Response> {
    let subject = source_publisher(&a, &h).await?;
    let row = source_row(&a, &key).await?;
    check_source_row(&a, &row, &subject)?;
    let id = row.get_object_id("_id").map_err(|_| BAD_DATA)?;
    if row.get_str("stage").ok() != Some("ready") {
        let result = a.problem_provisioner.resume(id).await;
        if !matches!(
            result,
            Ok(_)
                | Err(provisioning::ResumeError::Changed | provisioning::ResumeError::NotPublished)
        ) {
            return Err(ApiError(
                StatusCode::SERVICE_UNAVAILABLE,
                "provisioning_unavailable",
            ));
        }
    }
    Ok(source_view(&a, load(&a, id).await?).await?.into_response())
}
