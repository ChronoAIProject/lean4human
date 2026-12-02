use super::*;
use crate::proofs::{positive_proofs, proof_binding, proof_lookup_filter, sha, ProofRecord};
use crate::publishing::MAX_SUBJECT_BYTES;
use crate::research_ids::ResearchId;
use axum::extract::{Path, RawQuery};
use futures_util::TryStreamExt;
use mongodb::{
    bson::{doc, oid::ObjectId, Document},
    options::IndexOptions,
    Collection, Database, IndexModel,
};
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;
use url::Url;
use utoipa::ToSchema;

const INVALID_QUERY: ApiError = ApiError(StatusCode::BAD_REQUEST, "invalid_catalog_query");
const INVALID_RECORD: ApiError =
    ApiError(StatusCode::SERVICE_UNAVAILABLE, "catalog_data_unavailable");
const MAX_TIME: Duration = Duration::from_secs(3);
const PROOF_PAGE_SIZE: usize = 20;
const MAX_LEGACY_SUBJECT_CHARS: usize = 80;
// Eight percent-encoded legacy labels can take 7,680 bytes before keys and other filters.
const MAX_BROWSE_QUERY_BYTES: usize = 10 * 1024;

#[derive(Default)]
pub struct PublicProblems {
    collection: OnceCell<Collection<Document>>,
}

impl PublicProblems {
    async fn collection(&self, db: &Database) -> Result<&Collection<Document>> {
        self.collection
            .get_or_try_init(|| async {
                let collection = db.collection("proofProblems");
                collection
                    .create_index(
                        IndexModel::builder()
                            .keys(doc! { "stage": 1, "number": -1 })
                            .options(
                                IndexOptions::builder()
                                    .name("public_problem_order".to_owned())
                                    .build(),
                            )
                            .build(),
                    )
                    .await?;
                collection
                    .create_index(
                        IndexModel::builder()
                            .keys(doc! { "stage": 1, "_id": -1 })
                            .options(
                                IndexOptions::builder()
                                    .name("public_problem_research_order".to_owned())
                                    .partial_filter_expression(research_rows())
                                    .build(),
                            )
                            .build(),
                    )
                    .await?;
                Ok(collection)
            })
            .await
    }
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ProofStatus {
    #[default]
    Unproved,
    Proved,
}

#[derive(Default)]
enum StatusFilter {
    #[default]
    Unproved,
    Proved,
    All,
}

struct Browse {
    status: StatusFilter,
    query: String,
    subjects: Vec<String>,
    before: Option<Cursor>,
    after: Option<Cursor>,
    limit: usize,
}

#[derive(Clone, Copy)]
enum Cursor {
    Legacy(i64),
    Research(ObjectId),
}

impl Cursor {
    fn parse(value: &str) -> Option<Self> {
        if let Some(id) = value.strip_prefix("id:") {
            return ObjectId::parse_str(id).ok().map(Self::Research);
        }
        number(value).map(Self::Legacy)
    }

    fn encode(self) -> String {
        match self {
            Self::Legacy(n) => n.to_string(),
            Self::Research(id) => format!("id:{id}"),
        }
    }
}

fn number(value: &str) -> Option<i64> {
    if value.is_empty() || value.len() > 19 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|n| *n > 0)
}

fn alias_number(value: &str) -> Option<i64> {
    let value = match value.get(..4) {
        Some(prefix) if prefix.eq_ignore_ascii_case("L4H-") => &value[4..],
        _ => value,
    };
    number(value.trim_start_matches('0'))
}

fn claim_id(value: &str) -> Option<ResearchId> {
    ResearchId::parse(value).filter(|id| id.kind == "claim" && id.version.is_none())
}

pub(crate) fn problem_identifier_filter(value: &str) -> Option<Document> {
    if let Some(n) = alias_number(value) {
        return Some(doc! { "number": { "$type": "long", "$eq": n } });
    }
    let id = claim_id(value)?;
    let exact = doc! { "researchId": value };
    if id.namespace == "1" {
        if let Some(n) = number(&id.serial) {
            return Some(doc! { "$or": [
                exact,
                {"researchId": null, "number": {"$type": "long", "$eq": n}}
            ] });
        }
    }
    Some(exact)
}

fn bounded(value: &str, max: usize) -> Result<&str> {
    let value = value.trim();
    if value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(INVALID_QUERY);
    }
    Ok(value)
}

fn params(raw: Option<&str>, max_bytes: usize) -> Result<url::form_urlencoded::Parse<'_>> {
    let raw = raw.unwrap_or_default();
    if raw.len() > max_bytes {
        return Err(INVALID_QUERY);
    }
    Ok(url::form_urlencoded::parse(raw.as_bytes()))
}

impl Browse {
    fn parse(raw: Option<&str>) -> Result<Self> {
        let mut browse = Self {
            status: StatusFilter::default(),
            query: String::new(),
            subjects: Vec::new(),
            before: None,
            after: None,
            limit: 20,
        };
        let mut seen = std::collections::HashSet::new();
        for (key, value) in params(raw, MAX_BROWSE_QUERY_BYTES)? {
            if key != "subject" && !seen.insert(key.clone().into_owned()) {
                return Err(INVALID_QUERY);
            }
            match key.as_ref() {
                "status" => {
                    browse.status = match value.as_ref() {
                        "unproved" => StatusFilter::Unproved,
                        "proved" => StatusFilter::Proved,
                        "all" => StatusFilter::All,
                        _ => return Err(INVALID_QUERY),
                    }
                }
                "q" => {
                    let value = value.trim();
                    browse.query = if claim_id(value.trim_start_matches('#')).is_some() {
                        value.to_owned()
                    } else {
                        bounded(value, 120)?.to_owned()
                    };
                }
                "subject" => {
                    let subject = value.trim();
                    if subject.is_empty()
                        || browse.subjects.len() == 8
                        || (subject.len() > MAX_SUBJECT_BYTES
                            && subject.chars().count() > MAX_LEGACY_SUBJECT_CHARS)
                        || subject.chars().any(char::is_control)
                    {
                        return Err(INVALID_QUERY);
                    }
                    browse.subjects.push(subject.to_owned());
                }
                "before" => browse.before = Some(Cursor::parse(&value).ok_or(INVALID_QUERY)?),
                "after" => browse.after = Some(Cursor::parse(&value).ok_or(INVALID_QUERY)?),
                "limit" => {
                    browse.limit =
                        number(&value).filter(|n| *n <= 50).ok_or(INVALID_QUERY)? as usize;
                }
                _ => return Err(INVALID_QUERY),
            }
        }
        if browse.after.is_some() && browse.before.is_some() {
            return Err(INVALID_QUERY);
        }
        Ok(browse)
    }

    fn filter(&self, research: bool) -> Option<Document> {
        let mut filter = doc! { "stage": "ready" };
        let cursor = self.before.or(self.after);
        // Canonical-only rows precede the historical numeric sequence. Their
        // order uses the publication record's immutable ObjectId.
        if research {
            filter.extend(research_rows());
            match cursor {
                Some(Cursor::Research(id)) => {
                    filter.insert("_id", doc! { (self.seek_operator()): id });
                }
                Some(Cursor::Legacy(_)) if self.before.is_some() => return None,
                _ => {}
            }
        } else {
            let mut range = doc! { "$type": "long", "$gt": 0_i64 };
            match cursor {
                Some(Cursor::Legacy(n)) => {
                    range.insert(self.seek_operator(), n);
                }
                Some(Cursor::Research(_)) if self.after.is_some() => return None,
                _ => {}
            }
            filter.insert("number", range);
        }
        if !self.subjects.is_empty() {
            filter.insert("subjects", doc! { "$in": &self.subjects });
        }
        if !self.query.is_empty() {
            if let Some(identity) = problem_identifier_filter(self.query.trim_start_matches('#')) {
                if bounded(&self.query, 120).is_ok() {
                    filter.insert("$or", vec![title_filter(&self.query), identity]);
                } else {
                    filter.extend(identity);
                }
            } else {
                filter.extend(title_filter(&self.query));
            }
        }
        Some(filter)
    }

    fn seek_operator(&self) -> &'static str {
        if self.after.is_some() {
            "$gt"
        } else {
            "$lt"
        }
    }
}

fn title_filter(value: &str) -> Document {
    let mut escaped = String::new();
    for c in value.chars() {
        if r"\.^$|?*+()[]{}".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    doc! { "title": { "$regex": escaped, "$options": "i" } }
}

fn ready() -> Document {
    doc! { "stage": "ready", "$or": [
        doc! { "number": { "$type": "long", "$gt": 0_i64 } },
        research_rows()
    ] }
}

fn research_rows() -> Document {
    doc! { "number": null, "researchId": {"$type": "string"}, "formalVersionId": {"$type": "string"} }
}

fn with_proof() -> Document {
    doc! {
        "$lookup": {
            "from": "proofRecords",
            "let": {
                "claim": "$researchId", "formal": "$formalVersionId", "number": "$number",
                "repo": "$repository.id", "installation": "$repository.installationId",
                "target": "$target.id", "digest": "$target.digest", "baseline": "$target.baselineSha"
            },
            "pipeline": [
                {"$match": proof_lookup_filter()},
                {"$limit": 1},
                {"$project": {"_id": 0, "proofSha": 1}}
            ],
            "as": "accepted"
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SummaryRow {
    #[serde(rename = "_id")]
    id: ObjectId,
    #[serde(flatten)]
    identity: IdentityRow,
    title: String,
    #[serde(default)]
    subjects: Vec<String>,
    status: ProofStatus,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdentityRow {
    number: Option<i64>,
    research_id: Option<String>,
    formal_version_id: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct PublicIdentity {
    /// Legacy decimal alias, or canonical research ID when no alias was assigned.
    number: String,
    research_id: String,
    formal_version_id: String,
}

impl IdentityRow {
    fn public(self) -> Result<PublicIdentity> {
        let alias = self.number.map(|n| n.to_string());
        let research_id = self
            .research_id
            .or_else(|| alias.as_ref().map(|n| format!("l4h:1:1:claim:{n}")))
            .filter(|value| claim_id(value).is_some())
            .ok_or(INVALID_RECORD)?;
        let formal_version_id = self
            .formal_version_id
            .or_else(|| alias.as_ref().map(|n| format!("l4h:1:1:formal:{n}@1")))
            .filter(|value| {
                ResearchId::parse(value)
                    .is_some_and(|id| id.kind == "formal" && id.version.is_some())
            })
            .ok_or(INVALID_RECORD)?;
        Ok(PublicIdentity {
            number: alias.unwrap_or_else(|| research_id.clone()),
            research_id,
            formal_version_id,
        })
    }
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct ProblemSummary {
    #[serde(flatten)]
    identity: PublicIdentity,
    title: String,
    subjects: Vec<String>,
    status: ProofStatus,
}

impl TryFrom<SummaryRow> for ProblemSummary {
    type Error = ApiError;

    fn try_from(row: SummaryRow) -> Result<Self> {
        Ok(Self {
            identity: row.identity.public()?,
            title: row.title,
            subjects: row.subjects,
            status: row.status,
        })
    }
}

impl SummaryRow {
    fn cursor(&self) -> String {
        self.identity
            .number
            .map_or(Cursor::Research(self.id), Cursor::Legacy)
            .encode()
    }
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct ProblemPage {
    problems: Vec<ProblemSummary>,
    next_before: Option<String>,
    previous_after: Option<String>,
}

/// Browse published problems. The default view shows unproved problems.
#[utoipa::path(get, path = "/api/v1/problems", operation_id = "listProofProblems",
    params(
        ("q" = Option<String>, Query, description = "Canonical claim ID, decimal or L4H alias, or literal title substring up to 120 characters"),
        ("status" = Option<String>, Query, description = "unproved (default), proved, or all"),
        ("subject" = Option<Vec<String>>, Query, style = Form, explode = true, description = "Up to eight repeated subject names, matched by union. Each name can be up to 192 UTF-8 bytes or 80 Unicode characters."),
        ("before" = Option<String>, Query, description = "Use nextBefore with the same filters. A cursor may be a legacy decimal or an opaque string."),
        ("after" = Option<String>, Query, description = "Use previousAfter with the same filters. Exclusive with before."),
        ("limit" = Option<u32>, Query, description = "Page size from 1 to 50, default 20")
    ),
    responses((status = 200, body = ProblemPage), (status = 400, description = "Invalid catalog query"), (status = 503, description = "Catalog unavailable"))
)]
async fn list(State(app): State<App>, RawQuery(raw): RawQuery) -> Result<Json<ProblemPage>> {
    let browse = Browse::parse(raw.as_deref())?;
    let collection = app.public_problems.collection(&app.store.db).await?;
    let mut rows = Vec::new();
    let partitions = if browse.after.is_some() {
        [false, true]
    } else {
        [true, false]
    };
    for research in partitions {
        let remaining = browse.limit + 1 - rows.len();
        if remaining == 0 {
            break;
        }
        if let Some(filter) = browse.filter(research) {
            rows.extend(read_page(collection, &browse, research, filter, remaining).await?);
        }
    }
    let more = rows.len() > browse.limit;
    rows.truncate(browse.limit);
    if browse.after.is_some() {
        rows.reverse();
    }
    let next_before = rows
        .last()
        .filter(|_| browse.after.is_some() || more)
        .map(SummaryRow::cursor);
    let previous_after = rows
        .first()
        .filter(|_| {
            if browse.after.is_some() {
                more
            } else {
                browse.before.is_some()
            }
        })
        .map(SummaryRow::cursor);
    Ok(Json(ProblemPage {
        problems: rows
            .into_iter()
            .map(TryInto::try_into)
            .collect::<Result<_>>()?,
        next_before,
        previous_after,
    }))
}

async fn read_page(
    collection: &Collection<Document>,
    browse: &Browse,
    research: bool,
    filter: Document,
    remaining: usize,
) -> Result<Vec<SummaryRow>> {
    let direction = if browse.after.is_some() { 1 } else { -1 };
    let sort = if research { "_id" } else { "number" };
    let limit = doc! { "$limit": remaining as i64 };
    let mut pipeline = vec![
        doc! { "$match": filter },
        doc! { "$sort": { (sort): direction } },
    ];
    if matches!(browse.status, StatusFilter::All) {
        pipeline.extend([limit, with_proof()]);
    } else {
        pipeline.push(with_proof());
        let exists = matches!(browse.status, StatusFilter::Proved);
        pipeline.extend([
            doc! { "$match": {"accepted.0": {"$exists": exists}} },
            limit,
        ]);
    }
    pipeline.push(doc! { "$project": {
        "_id": 1, "number": 1, "researchId": 1, "formalVersionId": 1, "title": 1, "subjects": 1,
        "status": {"$cond": [{"$gt": [{"$size": "$accepted"}, 0]}, "proved", "unproved"] }
    }});
    Ok(collection
        .aggregate(pipeline)
        .with_type()
        .max_time(MAX_TIME)
        .await?
        .try_collect()
        .await?)
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct Subjects {
    subjects: Vec<String>,
}

#[derive(Deserialize)]
struct SubjectRow {
    #[serde(rename = "_id")]
    name: String,
}

/// List up to 100 subject names used by published problems.
#[utoipa::path(get, path = "/api/v1/problems/subjects", operation_id = "listProofSubjects",
    responses((status = 200, body = Subjects), (status = 503, description = "Catalog unavailable"))
)]
async fn subjects(State(app): State<App>) -> Result<Json<Subjects>> {
    let collection = app.public_problems.collection(&app.store.db).await?;
    let pipeline = [
        doc! { "$match": ready() },
        doc! { "$unwind": "$subjects" },
        doc! { "$match": { "subjects": { "$type": "string", "$ne": "" } } },
        doc! { "$group": { "_id": "$subjects" } },
        doc! { "$sort": { "_id": 1 } },
        doc! { "$limit": 100 },
    ];
    let rows: Vec<SubjectRow> = collection
        .aggregate(pipeline)
        .with_type()
        .max_time(MAX_TIME)
        .await?
        .try_collect()
        .await?;
    Ok(Json(Subjects {
        subjects: rows.into_iter().map(|row| row.name).collect(),
    }))
}

#[derive(Deserialize, Serialize, ToSchema)]
struct Reference {
    citation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    locator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepositoryRow {
    id: String,
    url: String,
    installation_id: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct Repository {
    /// GitHub repository ID encoded as a decimal string.
    id: String,
    url: String,
    source_url: String,
    proof_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    contribution_url: Option<String>,
}

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct Target {
    id: String,
    digest: String,
    baseline_sha: String,
    source_path: String,
    proof_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    contribution_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DetailRow {
    #[serde(flatten)]
    identity: IdentityRow,
    title: String,
    statement: String,
    source: String,
    assumptions: String,
    lean_statement: String,
    #[serde(default)]
    subjects: Vec<String>,
    #[serde(default)]
    references: Vec<Reference>,
    repository: RepositoryRow,
    target: Target,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct PublicProof {
    proof_sha: String,
    commit_url: String,
    run_url: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct ProblemDetail {
    #[serde(flatten)]
    identity: PublicIdentity,
    title: String,
    status: ProofStatus,
    statement: String,
    source: String,
    assumptions: String,
    lean_statement: String,
    subjects: Vec<String>,
    references: Vec<Reference>,
    repository: Repository,
    target: Target,
    proofs: Vec<PublicProof>,
    next_proof_before: Option<String>,
}

fn external_url(text: &str) -> Option<Url> {
    let url = Url::parse(text).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

pub(crate) fn repository_url(text: &str) -> Option<Url> {
    let mut base = external_url(text)?;
    if base.origin().ascii_serialization() != "https://github.com"
        || base.query().is_some()
        || base.fragment().is_some()
    {
        return None;
    }
    let path = base.path().trim_end_matches('/');
    let mut parts = path.strip_prefix('/')?.split('/');
    if !parts.by_ref().take(2).all(|s| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    }) || path.matches('/').count() != 2
        || parts.next().is_some()
    {
        return None;
    }
    let path = path.to_owned();
    base.set_path(&path);
    Some(base)
}

pub(crate) fn github_link(
    root: &Url,
    parts: impl IntoIterator<Item = impl AsRef<str>>,
) -> Result<String> {
    let mut link = root.clone();
    {
        let mut path = link.path_segments_mut().map_err(|_| INVALID_RECORD)?;
        for part in parts {
            let part = part.as_ref();
            if part.is_empty() || matches!(part, "." | "..") || part.chars().any(char::is_control) {
                return Err(INVALID_RECORD);
            }
            path.push(part);
        }
    }
    Ok(link.into())
}

fn proof_cursor(raw: Option<&str>) -> Result<Option<String>> {
    let mut before = None;
    for (key, value) in params(raw, 4096)? {
        if key != "proofBefore" || before.is_some() || !sha(&value) {
            return Err(INVALID_QUERY);
        }
        before = Some(value.into_owned());
    }
    Ok(before)
}

/// Read a published problem, its pinned target and verified proof history.
#[utoipa::path(get, path = "/api/v1/problems/{number}", operation_id = "getProofProblem",
    params(
        ("number" = String, Path, description = "Canonical claim identifier or permanent decimal/L4H alias"),
        ("proofBefore" = Option<String>, Query, description = "Cursor for the next page of verified proof commits")
    ),
    responses((status = 200, body = ProblemDetail), (status = 400, description = "Invalid proof cursor"), (status = 404, description = "No published problem for that identifier"), (status = 503, description = "Catalog unavailable"))
)]
async fn detail(
    State(app): State<App>,
    Path(value): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<ProblemDetail>> {
    let identity = problem_identifier_filter(&value).ok_or(MISSING)?;
    let before = proof_cursor(raw.as_deref())?;
    let collection = app.public_problems.collection(&app.store.db).await?;
    let row = collection
        .clone_with_type::<DetailRow>()
        .find_one(doc! {"$and": [ready(), identity]})
        .projection(doc! {
            "_id": 0, "number": 1, "researchId": 1, "formalVersionId": 1, "title": 1,
            "statement": {"$ifNull": ["$frozen.statement", "$statement"]},
            "source": {"$ifNull": ["$frozen.source", "$source"]},
            "assumptions": {"$ifNull": ["$frozen.assumptions", "$assumptions"]},
            "leanStatement": {"$ifNull": ["$frozen.leanStatement", "$leanStatement"]},
            "subjects": 1, "references": 1,
            "repository.id": 1, "repository.url": 1, "repository.installationId": 1, "target": 1
        })
        .max_time(MAX_TIME)
        .await?
        .ok_or(MISSING)?;
    let base = repository_url(&row.repository.url).ok_or(INVALID_RECORD)?;
    if !sha(&row.target.baseline_sha) {
        return Err(INVALID_RECORD);
    }
    let pinned = |path: &str| {
        github_link(
            &base,
            ["blob", &row.target.baseline_sha]
                .into_iter()
                .chain(path.split('/')),
        )
    };
    let repository = Repository {
        id: row.repository.id.clone(),
        url: base.to_string(),
        source_url: pinned(&row.target.source_path)?,
        proof_url: pinned(&row.target.proof_path)?,
        contribution_url: row.target.contribution_url.as_ref().and_then(|stored| {
            let mut expected = base.join(&format!("{}/new/main", base.path())).ok()?;
            expected
                .query_pairs_mut()
                .append_pair("filename", &row.target.proof_path);
            (expected.as_str() == stored).then(|| stored.clone())
        }),
    };
    let proofs = app.store.proof_records().await?;
    let key = positive_proofs(proof_binding(
        row.repository
            .installation_id
            .as_deref()
            .unwrap_or_default(),
        &row.repository.id,
        &row.target.id,
        &row.target.digest,
        &row.target.baseline_sha,
    ));
    let mut page_key = key.clone();
    if let Some(before) = &before {
        page_key.insert("proofSha", doc! {"$lt": before});
    }
    let mut history: Vec<ProofRecord> = proofs
        .find(page_key)
        .projection(doc! {"_id": 0, "proofSha": 1, "runId": 1, "runAttempt": 1, "runUrl": 1})
        .sort(doc! {"proofSha": -1})
        .limit(PROOF_PAGE_SIZE as i64 + 1)
        .max_time(MAX_TIME)
        .await?
        .try_collect()
        .await?;
    let more = history.len() > PROOF_PAGE_SIZE;
    history.truncate(PROOF_PAGE_SIZE);
    let next_proof_before = history
        .last()
        .filter(|_| more)
        .map(|proof| proof.proof_sha.clone());
    let mut proved = !history.is_empty();
    if !proved && before.is_some() {
        proved = proofs
            .find_one(key)
            .projection(doc! {"_id": 0, "proofSha": 1})
            .max_time(MAX_TIME)
            .await?
            .is_some();
    }
    let proofs = history
        .into_iter()
        .map(|proof| {
            let run_url = proof.run_url(base.as_str());
            Ok(PublicProof {
                commit_url: github_link(&base, ["commit", &proof.proof_sha])?,
                proof_sha: proof.proof_sha,
                run_url,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let references = row
        .references
        .into_iter()
        .map(|mut reference| {
            reference.url = reference
                .url
                .as_deref()
                .and_then(external_url)
                .map(Into::into);
            reference
        })
        .collect();
    Ok(Json(ProblemDetail {
        identity: row.identity.public()?,
        title: row.title,
        status: if proved {
            ProofStatus::Proved
        } else {
            ProofStatus::Unproved
        },
        statement: row.statement,
        source: row.source,
        assumptions: row.assumptions,
        lean_statement: row.lean_statement,
        subjects: row.subjects,
        references,
        repository,
        target: row.target,
        proofs,
        next_proof_before,
    }))
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, detail, subjects),
    components(schemas(
        ProofStatus,
        PublicIdentity,
        ProblemPage,
        ProblemSummary,
        ProblemDetail,
        Reference,
        Repository,
        Target,
        PublicProof,
        Subjects
    ))
)]
pub struct ProblemCatalog;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/v1/problems", get(list))
        .route("/api/v1/problems/subjects", get(subjects))
        .route("/api/v1/problems/{number}", get(detail))
}
