use super::*;
use crate::proofs::{
    disproved_lookup_filter, negative_proofs, positive_proofs, proof_binding, proof_lookup_filter,
    sha, ProofRecord,
};
use crate::publishing::MAX_SUBJECT_BYTES;
use axum::extract::{Path, RawQuery};
use futures_util::TryStreamExt;
use mongodb::{
    bson::{doc, Document},
    options::{Collation, IndexOptions},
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
// MongoDB prefilter for stored identifiers. Rust uses problem_ids::valid at the boundary.
const PROBLEM_ID_PATTERN: &str = r"^L4H-[0-9]{8}-[0-9]{6}-[0-9A-F]{4}(?:[0-9A-F]{2}){0,6}-(?=[A-Za-z0-9-]*[A-Za-z])[A-Za-z0-9]+(?:-[A-Za-z0-9]+)*\z";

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
                            .keys(doc! { "stage": 1, "problemId": -1, "number": -1 })
                            .options(
                                IndexOptions::builder()
                                    .name("public_problem_id_order".to_owned())
                                    .collation(catalog_collation())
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
    Disproved,
    Conflicting,
}

impl ProofStatus {
    fn from_evidence(proved: bool, disproved: bool) -> Self {
        match (proved, disproved) {
            (false, false) => Self::Unproved,
            (true, false) => Self::Proved,
            (false, true) => Self::Disproved,
            (true, true) => Self::Conflicting,
        }
    }
}

struct Browse {
    status: Option<ProofStatus>,
    query: String,
    subjects: Vec<String>,
    before: Option<Identifier>,
    after: Option<Identifier>,
    limit: usize,
}

fn number(value: &str) -> Option<i64> {
    if value.is_empty() || value.len() > 120 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.trim_start_matches('0').parse().ok()
}

enum Identifier {
    Canonical(String),
    Legacy(i64),
}

impl Identifier {
    fn parse(value: &str) -> Option<Self> {
        if crate::problem_ids::valid(value) {
            return Some(Self::Canonical(value.to_owned()));
        }
        let digits = match value.get(..4) {
            Some(prefix) if prefix.eq_ignore_ascii_case("L4H-") => &value[4..],
            _ => value,
        };
        number(digits).map(Self::Legacy)
    }

    fn filter(self) -> Document {
        match self {
            Self::Canonical(id) => doc! {"problemId": id},
            Self::Legacy(number) => doc! {"number": {"$type": "long", "$eq": number}},
        }
    }

    fn page_filter(&self, after: bool) -> Document {
        // Canonical IDs sort by date, time and then the exact identifier. MongoDB
        // only compares ranges within a BSON type, so include the other group explicitly.
        match (self, after) {
            (Self::Canonical(id), true) => doc! {"problemId": {"$gt": id}},
            (Self::Canonical(id), false) => doc! {"$or": [
                {"problemId": {"$lt": id}}, {"problemId": null}
            ]},
            (Self::Legacy(number), true) => doc! {"$or": [
                {"problemId": {"$gt": ""}}, {"problemId": null, "number": {"$gt": number}}
            ]},
            (Self::Legacy(number), false) => doc! {"problemId": null, "number": {"$lt": number}},
        }
    }
}

pub(crate) fn problem_identifier_filter(value: &str) -> Option<Document> {
    Identifier::parse(value).map(Identifier::filter)
}

pub(crate) fn catalog_collation() -> Collation {
    Collation::builder().locale("simple").build()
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
            status: Some(ProofStatus::Unproved),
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
                        "unproved" => Some(ProofStatus::Unproved),
                        "proved" => Some(ProofStatus::Proved),
                        "disproved" => Some(ProofStatus::Disproved),
                        "conflicting" => Some(ProofStatus::Conflicting),
                        "all" => None,
                        _ => return Err(INVALID_QUERY),
                    }
                }
                "q" => browse.query = bounded(&value, 120)?.to_owned(),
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
                "before" => browse.before = Some(Identifier::parse(&value).ok_or(INVALID_QUERY)?),
                "after" => browse.after = Some(Identifier::parse(&value).ok_or(INVALID_QUERY)?),
                "limit" => {
                    browse.limit = number(&value)
                        .filter(|n| value.len() <= 19 && *n <= 50)
                        .ok_or(INVALID_QUERY)? as usize;
                }
                _ => return Err(INVALID_QUERY),
            }
        }
        if browse.after.is_some() && browse.before.is_some() {
            return Err(INVALID_QUERY);
        }
        Ok(browse)
    }

    fn filter(&self) -> Document {
        let mut filter = ready();
        if !self.subjects.is_empty() {
            filter.insert("subjects", doc! { "$in": &self.subjects });
        }
        if !self.query.is_empty() {
            let title = doc! { "title": { "$regex": literal_regex(&self.query), "$options": "i" } };
            if let Some(id) = problem_identifier_filter(self.query.trim_start_matches('#')) {
                filter.insert("$or", vec![title, id]);
            } else {
                filter.extend(title);
            }
        }
        filter
    }
}

fn literal_regex(value: &str) -> String {
    let mut escaped = String::new();
    for c in value.chars() {
        if r"\.^$|?*+()[]{}".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

pub(crate) fn ready() -> Document {
    doc! {"stage": "ready", "$jsonSchema": {"anyOf": [
        {"required": ["problemId"], "properties": {
            "problemId": {"bsonType": "string", "pattern": PROBLEM_ID_PATTERN, "maxLength": 100}
        }},
        {"required": ["number"], "properties": {
            "problemId": {"bsonType": "null"}, "number": {"bsonType": "long", "minimum": 1_i64}
        }}
    ]}}
}

fn with_evidence(filter: Document, output: &str) -> Document {
    doc! {
        "$lookup": {
            "from": "proofRecords",
            "let": {
                "repo": "$repository.id", "installation": "$repository.installationId",
                "target": "$target.id", "digest": "$target.digest", "baseline": "$target.baselineSha"
            },
            "pipeline": [
                {"$match": filter},
                {"$limit": 1},
                {"$project": {"_id": 0, "proofSha": 1}}
            ],
            "as": output
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SummaryRow {
    problem_id: Option<String>,
    number: Option<i64>,
    title: String,
    #[serde(default)]
    subjects: Vec<String>,
    proved: bool,
    disproved: bool,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct ProblemSummary {
    /// Permanent, exact-case proposition identifier.
    problem_id: Option<String>,
    /// Positive problem number encoded as a decimal string.
    number: Option<String>,
    title: String,
    subjects: Vec<String>,
    status: ProofStatus,
}

impl TryFrom<SummaryRow> for ProblemSummary {
    type Error = ApiError;

    fn try_from(row: SummaryRow) -> Result<Self> {
        let (problem_id, number) = public_identity(row.problem_id, row.number)?;
        Ok(Self {
            problem_id,
            number,
            title: row.title,
            subjects: row.subjects,
            status: ProofStatus::from_evidence(row.proved, row.disproved),
        })
    }
}

pub(crate) fn public_identity(
    problem_id: Option<String>,
    number: Option<i64>,
) -> Result<(Option<String>, Option<String>)> {
    let number = number.filter(|n| *n > 0).map(|n| n.to_string());
    match problem_id.as_deref().map(crate::problem_ids::valid) {
        Some(true) => Ok((problem_id, number)),
        None if number.is_some() => Ok((None, number)),
        _ => Err(INVALID_RECORD),
    }
}

impl ProblemSummary {
    fn cursor(&self) -> Option<String> {
        self.problem_id.clone().or_else(|| self.number.clone())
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
        ("q" = Option<String>, Query, description = "Literal title substring, decimal number, or L4H identifier, up to 120 characters"),
        ("status" = Option<String>, Query, description = "unproved (default), proved, disproved, conflicting, or all"),
        ("subject" = Option<Vec<String>>, Query, style = Form, explode = true, description = "Up to eight repeated subject names, matched by union. Each name can be up to 192 UTF-8 bytes or 80 Unicode characters."),
        ("before" = Option<String>, Query, description = "Next page cursor. Use with the same filters"),
        ("after" = Option<String>, Query, description = "Previous page cursor. Exclusive with before"),
        ("limit" = Option<u32>, Query, description = "Page size from 1 to 50, default 20")
    ),
    responses((status = 200, body = ProblemPage), (status = 400, description = "Invalid catalog query"), (status = 503, description = "Catalog unavailable"))
)]
async fn list(State(app): State<App>, RawQuery(raw): RawQuery) -> Result<Json<ProblemPage>> {
    let browse = Browse::parse(raw.as_deref())?;
    let collection = app.public_problems.collection(&app.store.db).await?;
    let sort = if browse.after.is_some() { 1 } else { -1 };
    let mut pipeline = vec![doc! { "$match": browse.filter() }];
    if let Some((cursor, after)) = browse
        .before
        .as_ref()
        .map(|cursor| (cursor, false))
        .or_else(|| browse.after.as_ref().map(|cursor| (cursor, true)))
    {
        pipeline.push(doc! {"$match": cursor.page_filter(after)});
    }
    pipeline.push(doc! {"$sort": {"problemId": sort, "number": sort}});
    let limit = doc! {"$limit": browse.limit as i64 + 1};
    if browse.status.is_none() {
        pipeline.push(limit.clone());
    }
    pipeline.extend([
        with_evidence(proof_lookup_filter(), "positive"),
        with_evidence(disproved_lookup_filter(), "negative"),
    ]);
    if let Some(status) = browse.status {
        pipeline.extend([
            doc! {"$match": {
                "positive.0": {"$exists": matches!(status, ProofStatus::Proved | ProofStatus::Conflicting)},
                "negative.0": {"$exists": matches!(status, ProofStatus::Disproved | ProofStatus::Conflicting)}
            }},
            limit,
        ]);
    }
    pipeline.push(doc! {"$project": {
        "_id": 0, "problemId": 1, "number": 1, "title": 1, "subjects": 1,
        "proved": {"$gt": [{"$size": "$positive"}, 0]},
        "disproved": {"$gt": [{"$size": "$negative"}, 0]}
    }});
    let mut rows: Vec<SummaryRow> = collection
        .aggregate(pipeline)
        .with_type()
        .collation(catalog_collation())
        .max_time(MAX_TIME)
        .await?
        .try_collect()
        .await?;
    let more = rows.len() > browse.limit;
    rows.truncate(browse.limit);
    if browse.after.is_some() {
        rows.reverse();
    }
    let problems = rows
        .into_iter()
        .map(ProblemSummary::try_from)
        .collect::<Result<Vec<_>>>()?;
    let next_before = problems
        .last()
        .filter(|_| browse.after.is_some() || more)
        .and_then(ProblemSummary::cursor);
    let previous_after = problems
        .first()
        .filter(|_| {
            if browse.after.is_some() {
                more
            } else {
                browse.before.is_some()
            }
        })
        .and_then(ProblemSummary::cursor);
    Ok(Json(ProblemPage {
        problems,
        next_before,
        previous_after,
    }))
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
    problem_id: Option<String>,
    number: Option<i64>,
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
    pull_request_url: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
struct ProblemDetail {
    problem_id: Option<String>,
    number: Option<String>,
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
    disproofs: Vec<PublicProof>,
    next_disproof_before: Option<String>,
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

#[derive(Default)]
struct EvidenceCursors {
    proof: Option<String>,
    disproof: Option<String>,
}

fn proof_cursors(raw: Option<&str>) -> Result<EvidenceCursors> {
    let mut cursors = EvidenceCursors::default();
    for (key, value) in params(raw, 4096)? {
        let before = match key.as_ref() {
            "proofBefore" => &mut cursors.proof,
            "disproofBefore" => &mut cursors.disproof,
            _ => return Err(INVALID_QUERY),
        };
        if before.is_some() || !sha(&value) {
            return Err(INVALID_QUERY);
        }
        *before = Some(value.into_owned());
    }
    Ok(cursors)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvidenceRow {
    #[serde(flatten)]
    record: ProofRecord,
    pull_request_number: Option<String>,
}

struct EvidencePage {
    exists: bool,
    entries: Vec<PublicProof>,
    next_before: Option<String>,
}

async fn evidence_page(
    collection: &Collection<EvidenceRow>,
    filter: Document,
    before: Option<String>,
    repository: &Url,
) -> Result<EvidencePage> {
    let mut page_filter = filter.clone();
    if let Some(before) = &before {
        page_filter.insert("proofSha", doc! {"$lt": before});
    }
    let mut history: Vec<EvidenceRow> = collection
        .find(page_filter)
        .projection(doc! {
            "_id": 0, "proofSha": 1, "runId": 1, "runAttempt": 1, "runUrl": 1, "pullRequestNumber": 1
        })
        .sort(doc! {"proofSha": -1})
        .limit(PROOF_PAGE_SIZE as i64 + 1)
        .collation(catalog_collation())
        .max_time(MAX_TIME)
        .await?
        .try_collect()
        .await?;
    let exists = !history.is_empty()
        || (before.is_some()
            && collection
                .clone_with_type::<Document>()
                .find_one(filter)
                .projection(doc! {"_id": 1})
                .collation(catalog_collation())
                .max_time(MAX_TIME)
                .await?
                .is_some());
    let more = history.len() > PROOF_PAGE_SIZE;
    history.truncate(PROOF_PAGE_SIZE);
    let next_before = history
        .last()
        .filter(|_| more)
        .map(|proof| proof.record.proof_sha.clone());
    let entries = history
        .into_iter()
        .map(|row| {
            let proof = row.record;
            let run_url = proof.run_url(repository.as_str());
            let pull_request_url = row
                .pull_request_number
                .as_deref()
                .map(|number| github_link(repository, ["pull", number]))
                .transpose()?;
            Ok(PublicProof {
                commit_url: github_link(repository, ["commit", &proof.proof_sha])?,
                proof_sha: proof.proof_sha,
                run_url,
                pull_request_url,
            })
        })
        .collect::<Result<_>>()?;
    Ok(EvidencePage {
        exists,
        entries,
        next_before,
    })
}

/// Read a published problem, its pinned target and verified proof and disproof history.
#[utoipa::path(get, path = "/api/v1/problems/{number}", operation_id = "getProofProblem",
    params(
        ("number" = String, Path, description = "Exact-case proposition identifier or legacy decimal number or L4H alias"),
        ("proofBefore" = Option<String>, Query, description = "Cursor for the next page of verified proof commits"),
        ("disproofBefore" = Option<String>, Query, description = "Cursor for the next page of verified disproof commits")
    ),
    responses((status = 200, body = ProblemDetail), (status = 400, description = "Invalid evidence cursor"), (status = 404, description = "No published problem for that identifier"), (status = 503, description = "Catalog unavailable"))
)]
async fn detail(
    State(app): State<App>,
    Path(value): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<ProblemDetail>> {
    let mut filter = ready();
    filter.extend(problem_identifier_filter(&value).ok_or(MISSING)?);
    let cursors = proof_cursors(raw.as_deref())?;
    let collection = app.public_problems.collection(&app.store.db).await?;
    let row = collection
        .clone_with_type::<DetailRow>()
        .find_one(filter)
        .projection(doc! {
            "_id": 0, "problemId": 1, "number": 1, "title": 1,
            "statement": {"$ifNull": ["$frozen.statement", "$statement"]},
            "source": {"$ifNull": ["$frozen.source", "$source"]},
            "assumptions": {"$ifNull": ["$frozen.assumptions", "$assumptions"]},
            "leanStatement": {"$ifNull": ["$frozen.leanStatement", "$leanStatement"]},
            "subjects": 1, "references": 1,
            "repository.id": 1, "repository.url": 1, "repository.installationId": 1, "target": 1
        })
        .collation(catalog_collation())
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
    let evidence = app.store.proof_records().await?.clone_with_type();
    let binding = proof_binding(
        row.repository
            .installation_id
            .as_deref()
            .unwrap_or_default(),
        &row.repository.id,
        &row.target.id,
        &row.target.digest,
        &row.target.baseline_sha,
    );
    let (proofs, disproofs) = tokio::try_join!(
        evidence_page(
            &evidence,
            positive_proofs(binding.clone()),
            cursors.proof,
            &base
        ),
        evidence_page(&evidence, negative_proofs(binding), cursors.disproof, &base),
    )?;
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
    let (problem_id, number) = public_identity(row.problem_id, row.number)?;
    Ok(Json(ProblemDetail {
        problem_id,
        number,
        title: row.title,
        status: ProofStatus::from_evidence(proofs.exists, disproofs.exists),
        statement: row.statement,
        source: row.source,
        assumptions: row.assumptions,
        lean_statement: row.lean_statement,
        subjects: row.subjects,
        references,
        repository,
        target: row.target,
        proofs: proofs.entries,
        next_proof_before: proofs.next_before,
        disproofs: disproofs.entries,
        next_disproof_before: disproofs.next_before,
    }))
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, detail, subjects),
    components(schemas(
        ProofStatus,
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
