use super::*;
use axum::{extract::Query, http::Method};
use futures_util::TryStreamExt;
use mongodb::{
    bson::{doc, Bson, Document, Uuid},
    options::ReturnDocument,
    Collection,
};
use serde::{Deserialize, Serialize};

mod decision;

/// Every entry has an authenticated proxy consumer. Browser-only routes have no Key grant.
pub(crate) const ACTIONS: &[&str] = &[
    "getMyIdentity",
    "getDiscussionContext",
    "listDiscussionThreads",
    "createDiscussionThread",
    "getDiscussionThread",
    "updateDiscussionThread",
    "listDiscussionComments",
    "createDiscussionComment",
    "updateDiscussionComment",
    permissions::READ_PROBLEMS.id,
    permissions::EDIT_PROBLEMS.id,
    permissions::PUBLISH_PROBLEMS.id,
    permissions::REVIEW_PROOFS.id,
];
const CONFLICT: ApiError = ApiError(StatusCode::CONFLICT, "key_policy_conflict");

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Owner {
    Personal,
    Organization,
}

impl Owner {
    fn label(self) -> &'static str {
        match self {
            Self::Personal => "personal",
            Self::Organization => "organization",
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Credential {
    AgentKey {
        key_id: String,
        owner_id: String,
        owner_type: Owner,
    },
    Session,
    Oauth,
    ServiceAccount,
}

fn uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|id| id.to_string() == value)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Policy {
    key_id: String,
    owner_type: Owner,
    owner_id: String,
    revision: i64,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    owner_actions: Option<Vec<String>>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    site_actions: Option<Vec<String>>,
}
impl Policy {
    fn view(self) -> Value {
        json!({"id":self.key_id, "name":self.key_id, "ownerType":self.owner_type, "ownerId":self.owner_id,
            "revision":self.revision, "ownerActions":self.owner_actions, "siteActions":self.site_actions})
    }
}
fn allows(set: Option<&[String]>, action: &str) -> bool {
    set.is_none_or(|actions| actions.iter().any(|a| a == action))
}

fn collection(a: &App) -> Collection<Policy> {
    a.store.db.collection("agentKeyPermissions")
}

pub(crate) fn namespace(issuer: &str, audience: &str) -> String {
    json!([issuer, audience]).to_string()
}

/// A deployment shares restrictions across all of its accepted service connections.
pub(crate) async fn authorize(a: &App, claims: &Value, action: &str) -> Result<()> {
    if !ACTIONS.contains(&action) {
        return Err(DENIED);
    }
    let issuer = namespace(
        claims["iss"].as_str().ok_or(identity::BAD)?,
        claims["aud"].as_str().ok_or(identity::BAD)?,
    );
    // Older signers cannot attribute a request. They may call an operation only
    // while every associated key in this deployment is allowed that operation.
    if claims.get("nyx_credential").is_none() {
        let restricted = collection(a).find_one(doc!{
            "_id":{"$gt":{"issuer":&issuer,"key":""},"$lt":{"issuer":&issuer,"key":"~"}},
            "$or":[{"ownerActions":{"$type":"array","$ne":action}},{"siteActions":{"$type":"array","$ne":action}}]
        }).await?;
        return if restricted.is_none() {
            Ok(())
        } else {
            Err(DENIED)
        };
    }
    let credential: Credential =
        serde_json::from_value(claims["nyx_credential"].clone()).map_err(|_| identity::BAD)?;
    let Credential::AgentKey {
        key_id,
        owner_type,
        owner_id,
    } = credential
    else {
        return Ok(());
    };
    if !uuid(&key_id) || !uuid(&owner_id) {
        return Err(identity::BAD);
    }
    let id = doc! {"issuer":&issuer,"key":&key_id};
    let keys = collection(a);
    let policy = if let Some(row) = keys.find_one(doc! {"_id":&id}).await? {
        row
    } else {
        keys.find_one_and_update(
            doc! {"_id":&id},
            doc! {"$setOnInsert":{
                "keyId":&key_id,"ownerType":owner_type.label(),"ownerId":&owner_id,
                "revision":0_i64, "ownerActions":Bson::Null,"siteActions":Bson::Null
            }},
        )
        .upsert(true)
        .return_document(ReturnDocument::After)
        .await?
        .ok_or(DENIED)?
    };
    if policy.key_id != key_id || policy.owner_type != owner_type || policy.owner_id != owner_id {
        return Err(identity::BAD);
    }
    if decision::permitted(
        allows(policy.owner_actions.as_deref(), action),
        allows(policy.site_actions.as_deref(), action),
    ) {
        Ok(())
    } else {
        Err(DENIED)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Scope {
    #[default]
    Personal,
    Organization,
    Site,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Page {
    #[serde(default)]
    scope: Scope,
    organization_id: Option<String>,
    after: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Edit {
    subject: String,
    scope: Scope,
    organization_id: Option<String>,
    key_id: String,
    revision: i64,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    actions: Option<Vec<String>>,
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/v1/account/agent-keys", get(list).put(save))
        .layer(axum::extract::DefaultBodyLimit::max(16 * 1024))
}

struct Manager {
    subject: String,
    issuer: String,
    organizations: Vec<Value>,
    organizations_unavailable: bool,
    site: bool,
    scope: Scope,
    organization_id: Option<String>,
}

impl Manager {
    async fn load(
        a: &App,
        headers: &HeaderMap,
        method: &Method,
        scope: Scope,
        org: Option<String>,
    ) -> Result<Self> {
        let actor = auth::actor(a, headers, method, None).await?.ok_or(LOGIN)?;
        if actor.kind != "browser" {
            return Err(DENIED);
        }
        let issuer = auth::manager_issuer(a).await?;
        if (scope == Scope::Organization) != org.is_some()
            || org.as_deref().is_some_and(|id| !auth::org_id(id))
        {
            return Err(invalid("invalid_owner"));
        }
        let observed = actor.organizations(a).await;
        let organizations_unavailable = observed.is_err();
        if scope != Scope::Personal {
            if let Err(error) = &observed {
                return Err(*error);
            }
        }
        let organizations: Vec<_> = observed
            .unwrap_or_default()
            .into_iter()
            .filter(|item| item["role"] == "admin")
            .collect();
        let manages = |org: &str| organizations.iter().any(|item| item["id"] == org);
        let site = a.organization_id.as_deref().is_some_and(manages);
        if (scope == Scope::Site && !site) || org.as_deref().is_some_and(|id| !manages(id)) {
            return Err(DENIED);
        }
        Ok(Self {
            subject: actor.user.subject,
            issuer,
            organizations,
            organizations_unavailable,
            site,
            scope,
            organization_id: org,
        })
    }

    fn filter(&self) -> Document {
        match self.scope {
            Scope::Personal => doc! {"ownerType":"personal","ownerId":&self.subject},
            Scope::Organization => {
                doc! {"ownerType":"organization","ownerId":self.organization_id.as_deref().unwrap()}
            }
            Scope::Site => doc! {},
        }
    }

    fn view(&self, rows: Vec<Policy>, next: Option<String>) -> Json<Value> {
        Json(
            json!({"subject":self.subject,"scope":self.scope,"organizationId":self.organization_id,
            "organizations":self.organizations,"organizationsUnavailable":self.organizations_unavailable,
            "canManageSite":self.site,"actions":ACTIONS,"keys":rows.into_iter().map(Policy::view).collect::<Vec<_>>(),
            "nextCursor":next}),
        )
    }
}

const PAGE_SIZE: usize = 50;
async fn list(
    State(a): State<App>,
    headers: HeaderMap,
    Query(page): Query<Page>,
) -> Result<Json<Value>> {
    if page.after.as_deref().is_some_and(|id| !uuid(id)) {
        return Err(invalid("invalid_cursor"));
    }
    let manager =
        Manager::load(&a, &headers, &Method::GET, page.scope, page.organization_id).await?;
    let mut query = manager.filter();
    // Compound _id ordering bounds the scan to the pinned issuer and serves the next page.
    query.insert(
        "_id",
        doc! {
            "$gt":{"issuer":&manager.issuer,"key":page.after.as_deref().unwrap_or("")},
            "$lt":{"issuer":&manager.issuer,"key":"~"},
        },
    );
    let mut rows: Vec<Policy> = collection(&a)
        .find(query)
        .sort(doc! {"_id":1})
        .limit((PAGE_SIZE + 1) as i64)
        .await?
        .try_collect()
        .await?;
    let next = if rows.len() > PAGE_SIZE {
        rows.truncate(PAGE_SIZE);
        rows.last().map(|r| r.key_id.clone())
    } else {
        None
    };
    Ok(manager.view(rows, next))
}

async fn save(
    State(a): State<App>,
    headers: HeaderMap,
    Json(edit): Json<Edit>,
) -> Result<Json<Value>> {
    let manager =
        Manager::load(&a, &headers, &Method::PUT, edit.scope, edit.organization_id).await?;
    if manager.subject != edit.subject {
        return Err(ApiError(StatusCode::CONFLICT, "account_changed"));
    }
    if !uuid(&edit.key_id) || edit.revision < 0 || edit.revision == i64::MAX {
        return Err(invalid("invalid_key"));
    }
    let actions = match edit.actions {
        None => Bson::Null,
        Some(actions) => {
            let normalized: Vec<Bson> = ACTIONS
                .iter()
                .filter(|id| actions.iter().any(|a| a == **id))
                .map(|s| Bson::String((*s).into()))
                .collect();
            if normalized.len() != actions.len() {
                return Err(invalid("invalid_actions"));
            }
            Bson::Array(normalized)
        }
    };
    let mut query = manager.filter();
    query.insert("_id", doc! {"issuer":&manager.issuer,"key":&edit.key_id});
    query.insert("revision", edit.revision);
    let field = if edit.scope == Scope::Site {
        "siteActions"
    } else {
        "ownerActions"
    };
    let row = collection(&a)
        .find_one_and_update(
            query,
            doc! {"$set":{(field):actions},"$inc":{"revision":1_i64}},
        )
        .return_document(ReturnDocument::After)
        .await?
        .ok_or(CONFLICT)?;
    Ok(manager.view(vec![row], None))
}
