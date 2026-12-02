use super::*;
use axum::extract::{rejection::QueryRejection, Query};
use futures_util::TryStreamExt;
use mongodb::{
    bson::{deserialize_from_document, doc, Document},
    Collection, IndexModel,
};
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;
use utoipa::ToSchema;

const PAGE_SIZE: usize = 20;
const BAD_CURSOR: ApiError = ApiError(StatusCode::BAD_REQUEST, "invalid_contribution_cursor");
const BAD_RECORD: ApiError = ApiError(
    StatusCode::SERVICE_UNAVAILABLE,
    "contribution_data_unavailable",
);
const BINDING_CHANGED: ApiError = ApiError(StatusCode::CONFLICT, "github_binding_changed");
const DECIMAL: &str = r"^[1-9][0-9]{0,19}\z";

#[derive(Default)]
pub(crate) struct AccountContributions {
    records: OnceCell<Collection<Document>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContributionQuery {
    cursor: Option<String>,
}

fn cursor_pair(cursor: &str) -> Result<(&str, &str)> {
    let pair = cursor.split_once(':').ok_or(BAD_CURSOR)?;
    if [pair.0, pair.1].into_iter().all(|id| {
        !id.starts_with('0')
            && id.bytes().all(|byte| byte.is_ascii_digit())
            && id.parse::<u64>().is_ok()
    }) {
        Ok(pair)
    } else {
        Err(BAD_CURSOR)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    repository_id: String,
    repository_url: String,
    problem_number: Option<i64>,
    research_id: Option<String>,
    formal_version_id: Option<String>,
    problem_title: String,
    pull_request_number: String,
    proof_sha: String,
    run_id: String,
    run_attempt: i64,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Contribution {
    repository_id: String,
    problem_number: String,
    research_id: String,
    formal_version_id: String,
    problem_title: String,
    pull_request_number: String,
    proof_sha: String,
    commit_url: String,
    pull_request_url: String,
    run_url: String,
}

impl TryFrom<Row> for Contribution {
    type Error = ApiError;

    fn try_from(row: Row) -> Result<Self> {
        let root = problems::repository_url(&row.repository_url).ok_or(BAD_RECORD)?;
        let (research_id, formal_version_id) = proofs::publication_ids(
            row.research_id.as_deref(),
            row.formal_version_id.as_deref(),
            row.problem_number,
        )
        .ok_or(BAD_RECORD)?;
        let problem_number = row
            .problem_number
            .map(|n| n.to_string())
            .unwrap_or_else(|| research_id.clone());
        Ok(Self {
            research_id,
            formal_version_id,
            commit_url: problems::github_link(&root, ["commit", &row.proof_sha])?,
            pull_request_url: problems::github_link(&root, ["pull", &row.pull_request_number])?,
            run_url: problems::github_link(
                &root,
                [
                    "actions",
                    "runs",
                    &row.run_id,
                    "attempts",
                    &row.run_attempt.to_string(),
                ],
            )?,
            repository_id: row.repository_id,
            problem_number,
            problem_title: row.problem_title,
            pull_request_number: row.pull_request_number,
            proof_sha: row.proof_sha,
        })
    }
}

#[derive(Default, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContributionPage {
    /// The current binding, or null when no GitHub account is linked.
    github_id: Option<String>,
    contributions: Vec<Contribution>,
    next_cursor: Option<String>,
}

fn pipeline(github_id: &str, after: Option<(&str, &str)>) -> Vec<Document> {
    let mut filter = doc! {
        "author.githubId": github_id,
        "$expr": { "$eq": ["$author.githubId", github_id] },
        "pullRequestNumber": { "$regex": DECIMAL },
        "runId": { "$regex": DECIMAL },
        "runAttempt": { "$type": ["int", "long"], "$gt": 0 },
    };
    if let Some((repository_id, pull_request_number)) = after {
        filter.insert("$or", [
            doc! { "repositoryId": { "$gt": repository_id } },
            doc! { "repositoryId": repository_id, "pullRequestNumber": { "$gt": pull_request_number } },
        ]);
    }
    vec![
        doc! { "$match": proofs::positive_proofs(filter) },
        doc! { "$lookup": {
            "from": "proofProblems",
            "localField": "repositoryId",
            "foreignField": "repository.id",
            "let": { "installation": "$installationId", "targetId": "$targetId", "digest": "$targetDigest", "baseline": "$baselineSha", "claim": "$researchId", "formal": "$formalVersionId" },
            "pipeline": [
                { "$match": {
                    "stage": "ready",
                    "$or": [{"researchId": {"$type": "string"}}, {"number": { "$type": "long", "$gt": 0_i64 }}],
                    "title": { "$type": "string", "$ne": "" },
                    "repository.url": { "$type": "string" },
                    "target.id": { "$type": "string", "$ne": "" },
                    "target.digest": { "$type": "string", "$ne": "" },
                    "$expr": { "$and": [
                        { "$eq": ["$repository.installationId", "$$installation"] },
                        { "$eq": ["$target.id", "$$targetId"] },
                        { "$eq": ["$target.digest", "$$digest"] },
                        { "$eq": ["$target.baselineSha", "$$baseline"] },
                        proofs::proof_pin_match("$researchId", "$formalVersionId", "$number", "$$claim", "$$formal"),
                    ] },
                } },
                { "$sort": { "number": 1 } },
                { "$limit": 1 },
                { "$project": { "_id": 0, "number": 1, "researchId": 1, "formalVersionId": 1, "title": 1, "repository.url": 1 } },
            ],
            "as": "problem",
        } },
        doc! { "$unwind": "$problem" },
        doc! { "$project": {
            "_id": 0,
            "repositoryId": 1, "pullRequestNumber": 1, "proofSha": 1, "runId": 1, "runAttempt": 1,
            "researchId": "$problem.researchId", "formalVersionId": "$problem.formalVersionId",
            "problemNumber": "$problem.number", "problemTitle": "$problem.title",
            "repositoryUrl": "$problem.repository.url",
            "numericRun": { "$toDecimal": "$runId" },
        } },
        // Keep one positive result for each repository and PR, using the greatest run and attempt.
        doc! { "$group": {
            "_id": { "repositoryId": "$repositoryId", "pullRequestNumber": "$pullRequestNumber" },
            "proof": { "$top": {
                "sortBy": { "numericRun": -1, "runAttempt": -1, "proofSha": 1, "problemNumber": 1 },
                "output": "$$ROOT",
            } },
        } },
        doc! { "$sort": { "_id.repositoryId": 1, "_id.pullRequestNumber": 1 } },
        doc! { "$limit": (PAGE_SIZE + 1) as i64 },
        doc! { "$replaceWith": "$proof" },
    ]
}

/// List verified proof contributions for the current browser account's GitHub binding.
#[utoipa::path(get, path = "/api/v1/account/contributions", security(("BrowserSession" = [])),
    params(("cursor" = Option<String>, Query, description = "The previous page's nextCursor")),
    responses((status = 200, body = ContributionPage),
        (status = 400, description = "Invalid cursor"),
        (status = 401, description = "NyxID sign-in required"),
        (status = 409, description = "Account or binding changed"),
        (status = 503, description = "Contribution data unavailable")))]
pub(crate) async fn list(
    State(app): State<App>,
    headers: HeaderMap,
    query: std::result::Result<Query<ContributionQuery>, QueryRejection>,
) -> Result<Json<ContributionPage>> {
    let (_, session) = auth::verified_browser_session(&app, &headers)?;
    let Query(query) = query.map_err(|_| BAD_CURSOR)?;
    let after = query.cursor.as_deref().map(cursor_pair).transpose()?;
    let Some(binding) = app.github.identity(&session).await? else {
        return Ok(Json(ContributionPage::default()));
    };
    let records = app
        .account_contributions
        .records
        .get_or_try_init(|| async {
            let collection = app.store.db.collection("proofRecords");
            collection
                .create_index(
                    IndexModel::builder()
                        .keys(
                            doc! {"author.githubId": 1, "repositoryId": 1, "pullRequestNumber": 1},
                        )
                        .build(),
                )
                .await?;
            Ok::<_, ApiError>(collection)
        })
        .await?;
    let mut rows: Vec<Document> = records
        .aggregate(pipeline(&binding.github_id, after))
        .max_time(Duration::from_secs(3))
        .await?
        .try_collect()
        .await?;
    if app
        .github
        .identity(&session)
        .await?
        .as_ref()
        .map(|identity| identity.github_id.as_str())
        != Some(binding.github_id.as_str())
    {
        return Err(BINDING_CHANGED);
    }
    let has_more = rows.len() > PAGE_SIZE;
    rows.truncate(PAGE_SIZE);
    let contributions: Vec<Contribution> = rows
        .into_iter()
        .map(|row| {
            let row = deserialize_from_document::<Row>(row).map_err(|_| BAD_RECORD)?;
            Contribution::try_from(row)
        })
        .collect::<Result<_>>()?;
    let next_cursor = contributions
        .last()
        .filter(|_| has_more)
        .map(|last| format!("{}:{}", last.repository_id, last.pull_request_number));
    Ok(Json(ContributionPage {
        github_id: Some(binding.github_id),
        contributions,
        next_cursor,
    }))
}
