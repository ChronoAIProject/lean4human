use crate::{store::Store, ApiError, Result, DENIED, MISSING};
use axum::http::StatusCode;
use mongodb::{
    bson::{doc, DateTime, Document},
    error::{ErrorKind, WriteFailure},
    Collection,
};

pub(crate) const ROOT: &str = "1";
pub(crate) const MAX_ID_BYTES: usize = 1024;
const MAX_NAMESPACE_BYTES: usize = MAX_ID_BYTES - "l4h:1::formal:1@1".len();
const MAX_ATTEMPTS: usize = 32;
const CHILD: &str = "namespace";
const BUSY: ApiError = ApiError(StatusCode::SERVICE_UNAVAILABLE, "research_allocator_busy");
const EXHAUSTED: ApiError = ApiError(
    StatusCode::SERVICE_UNAVAILABLE,
    "research_id_budget_exhausted",
);
const BAD_DATA: ApiError = ApiError(
    StatusCode::INTERNAL_SERVER_ERROR,
    "invalid_research_allocator_data",
);

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ResearchId {
    pub(crate) namespace: String,
    pub(crate) kind: String,
    pub(crate) serial: String,
    pub(crate) version: Option<String>,
}

impl ResearchId {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        if value.len() > MAX_ID_BYTES {
            return None;
        }
        let mut fields = value.strip_prefix("l4h:1:")?.splitn(3, ':');
        let namespace = fields.next()?;
        let kind = fields.next()?;
        let suffix = fields.next()?;
        let (serial, version) = match suffix.split_once('@') {
            Some((serial, version)) if positive_decimal(version) => (serial, Some(version)),
            Some(_) => return None,
            None => (suffix, None),
        };
        if !namespace_valid(namespace) || !object_kind(kind) || !positive_decimal(serial) {
            return None;
        }
        Some(Self {
            namespace: namespace.into(),
            kind: kind.into(),
            serial: serial.into(),
            version: version.map(str::to_owned),
        })
    }
}

fn namespace_valid(value: &str) -> bool {
    value.split('.').all(positive_decimal) && (value == ROOT || value.starts_with("1."))
}

pub(crate) fn issuance_namespace(value: &str) -> bool {
    value.len() <= MAX_NAMESPACE_BYTES && namespace_valid(value)
}

fn object_kind(kind: &str) -> bool {
    matches!(kind, "theory" | "work" | "claim" | "formal")
}

fn positive_decimal(value: &str) -> bool {
    value
        .as_bytes()
        .first()
        .is_some_and(|first| (b'1'..=b'9').contains(first))
        && value.bytes().all(|byte| byte.is_ascii_digit())
}

pub(crate) fn successor(value: &str) -> Option<String> {
    if !positive_decimal(value) {
        return None;
    }
    let mut digits = value.as_bytes().to_vec();
    for digit in digits.iter_mut().rev() {
        if *digit != b'9' {
            *digit += 1;
            return String::from_utf8(digits).ok();
        }
        *digit = b'0';
    }
    digits.insert(0, b'1');
    String::from_utf8(digits).ok()
}

pub(crate) fn legacy_ids(number: i64) -> (String, String) {
    (
        format!("l4h:1:{ROOT}:claim:{number}"),
        format!("l4h:1:{ROOT}:formal:{number}@1"),
    )
}

pub(crate) fn duplicate(error: &mongodb::error::Error) -> bool {
    matches!(error.kind.as_ref(),
        ErrorKind::Write(WriteFailure::WriteError(error)) if error.code == 11000
    )
}

async fn insert_once(
    collection: &Collection<Document>,
    id: Document,
    fields: Document,
) -> Result<()> {
    match collection
        .update_one(doc! {"_id": id}, doc! {"$setOnInsert": fields})
        .upsert(true)
        .await
    {
        Ok(_) => Ok(()),
        Err(error) if duplicate(&error) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn reservation_key(namespace: &str, kind: &str, request: &str) -> Document {
    doc! {"namespace": namespace, "kind": kind, "request": request}
}

async fn reserve(
    store: &Store,
    namespace: &str,
    kind: &str,
    request: &str,
    fits: impl Fn(&str) -> bool,
) -> Result<String> {
    let counters = store.durable_collection("researchIdCounters");
    let reservations = store.durable_collection("researchIdReservations");
    let stream = doc! {"namespace": namespace, "kind": kind};
    let key = reservation_key(namespace, kind, request);
    if let Some(row) = reservations.find_one(doc! {"_id": &key}).await? {
        return row
            .get_str("serial")
            .map(str::to_owned)
            .map_err(|_| BAD_DATA);
    }
    if counters.find_one(doc! {"_id": &stream}).await?.is_none() {
        let floor = match (namespace, kind) {
            (ROOT, "claim" | "formal") => store.legacy_problem_floor().await?.to_string(),
            _ => "0".into(),
        };
        insert_once(&counters, stream.clone(), doc! {"last": floor}).await?;
    }

    // A counter holds at most one unpublished reservation. Any caller can complete
    // it after a disconnect before another number is taken from the same stream.
    for _ in 0..MAX_ATTEMPTS {
        let counter = counters
            .find_one(doc! {"_id": &stream})
            .await?
            .ok_or(BAD_DATA)?;
        if let Some(row) = reservations.find_one(doc! {"_id": &key}).await? {
            return row
                .get_str("serial")
                .map(str::to_owned)
                .map_err(|_| BAD_DATA);
        }
        let last = counter.get_str("last").map_err(|_| BAD_DATA)?;
        if let Ok(pending) = counter.get_str("pending") {
            let pending_key = reservation_key(namespace, kind, pending);
            insert_once(&reservations, pending_key, doc! {"serial": last}).await?;
            counters
                .update_one(
                    doc! {"_id": &stream, "last": last, "pending": pending},
                    doc! {"$unset": {"pending": ""}},
                )
                .await?;
            if pending == request {
                return Ok(last.to_owned());
            }
            continue;
        }
        if last != "0" && !positive_decimal(last) {
            return Err(BAD_DATA);
        }
        let next = if last == "0" {
            Some("1".into())
        } else {
            successor(last)
        }
        .ok_or(BAD_DATA)?;
        if !fits(&next) {
            return Err(EXHAUSTED);
        }
        counters
            .update_one(
                doc! {"_id": &stream, "last": last, "pending": {"$exists": false}},
                doc! {"$set": {"last": next, "pending": request}},
            )
            .await?;
    }
    Err(BUSY)
}

pub(crate) async fn allocate(
    store: &Store,
    namespace: &str,
    kind: &str,
    reservation: &str,
) -> Result<String> {
    if !issuance_namespace(namespace)
        || !object_kind(kind)
        || reservation.is_empty()
        || reservation.len() > 512
    {
        return Err(crate::invalid("invalid_research_allocation"));
    }
    let prefix = format!("l4h:1:{namespace}:{kind}:");
    // Leave room for @1 so every allocated object's first revision can be cited.
    let serial = reserve(store, namespace, kind, reservation, |serial| {
        prefix.len() + serial.len() + 2 <= MAX_ID_BYTES
    })
    .await?;
    let id = format!("{prefix}{serial}");
    ResearchId::parse(&id)
        .filter(|id| id.version.is_none())
        .ok_or(BAD_DATA)?;
    Ok(id)
}

pub(crate) async fn bind_publication(store: &Store, namespace: &str, request: &str) -> Result<()> {
    let bindings = store.durable_collection("researchPublicationBindings");
    // A draft or delivery keeps its namespace across retries and competing requests.
    // Individual number reservations are scoped to that namespace and kind.
    match bindings
        .update_one(
            doc! {"_id": request, "namespace": namespace},
            doc! {"$setOnInsert": {"createdAt": DateTime::now()}},
        )
        .upsert(true)
        .await
    {
        Ok(_) => Ok(()),
        Err(error) if duplicate(&error) => {
            if bindings
                .find_one(doc! {"_id": request, "namespace": namespace})
                .await?
                .is_some()
            {
                Ok(())
            } else {
                Err(ApiError(
                    StatusCode::CONFLICT,
                    "research_publication_namespace_conflict",
                ))
            }
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn authorize_namespace(
    store: &Store,
    namespace: &str,
    subject: &str,
) -> Result<()> {
    if !issuance_namespace(namespace) {
        return Err(crate::invalid("invalid_research_namespace"));
    }
    if namespace == ROOT {
        return Ok(());
    }
    let ancestors: Vec<_> = namespace
        .match_indices('.')
        .skip(1)
        .map(|(end, _)| &namespace[..end])
        .collect();
    let grants = store.durable_collection("researchNamespaceGrants");
    let count = grants
        .count_documents(doc! {
            "revokedAt": {"$exists": false},
            "$or": [
                {"_id": namespace, "subject": subject},
                {"_id": {"$in": &ancestors}},
            ],
        })
        .await?;
    if count != 1 + ancestors.len() as u64 {
        return Err(DENIED);
    }
    Ok(())
}

pub(crate) async fn grant_child(
    store: &Store,
    parent: &str,
    actor: &str,
    request: &str,
    subject: &str,
) -> Result<String> {
    authorize_namespace(store, parent, actor).await?;
    if !crate::identity::ident(actor)
        || !crate::identity::ident(subject)
        || request.is_empty()
        || request.len() > 64
        || !request
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(crate::invalid("invalid_research_namespace_grant"));
    }
    let request = format!("{}:{actor}:{request}", actor.len());
    let serial = reserve(store, parent, CHILD, &request, |serial| {
        parent.len() + serial.len() < MAX_NAMESPACE_BYTES
    })
    .await?;
    let child = format!("{parent}.{serial}");
    let grants = store.durable_collection("researchNamespaceGrants");
    match grants
        .update_one(
            doc! {"_id": &child, "subject": subject},
            doc! {"$setOnInsert": {"createdAt": DateTime::now(), "createdBy": actor}},
        )
        .upsert(true)
        .await
    {
        Ok(_) => Ok(child),
        Err(error) if duplicate(&error) => {
            // A concurrent exact replay can race the initial upsert.
            if grants
                .find_one(doc! {"_id": &child, "subject": subject})
                .await?
                .is_some()
            {
                Ok(child)
            } else {
                Err(ApiError(
                    StatusCode::CONFLICT,
                    "research_namespace_grant_conflict",
                ))
            }
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) async fn revoke_child(store: &Store, namespace: &str, actor: &str) -> Result<()> {
    if !issuance_namespace(namespace) {
        return Err(crate::invalid("invalid_research_namespace"));
    }
    let (parent, _) = namespace.rsplit_once('.').ok_or(MISSING)?;
    authorize_namespace(store, parent, actor).await?;
    let grants = store.durable_collection("researchNamespaceGrants");
    let result = grants
        .update_one(
            doc! {"_id": namespace, "revokedAt": {"$exists": false}},
            doc! {"$set": {"revokedAt": DateTime::now(), "revokedBy": actor}},
        )
        .await?;
    if result.matched_count == 0 {
        grants
            .find_one(doc! {"_id": namespace})
            .await?
            .ok_or(MISSING)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_identifiers_at_the_byte_budget() {
        let namespace = format!("1{}", ".7".repeat(200));
        let serial = "9".repeat(40);
        let version =
            "4".repeat(MAX_ID_BYTES - "l4h:1::formal:@".len() - namespace.len() - serial.len());
        let id = format!("l4h:1:{namespace}:formal:{serial}@{version}");
        assert_eq!(id.len(), MAX_ID_BYTES);
        assert_eq!(
            ResearchId::parse(&id).unwrap(),
            ResearchId {
                namespace,
                kind: "formal".into(),
                serial,
                version: Some(version)
            }
        );
        assert!(ResearchId::parse(&format!("{id}1")).is_none());
        assert_eq!(ResearchId::parse("l4h:1:1:work:4").unwrap().version, None);
        for invalid in [
            "L4H:1:1:claim:1",
            "l4h:2:1:claim:1",
            "l4h:1:2:claim:1",
            "l4h:1:1.02:claim:1",
            "l4h:1:1.:claim:1",
            "l4h:1:1..2:claim:1",
            "l4h:1:1:claims:1",
            "l4h:1:1:claim:01",
            "l4h:1:1:claim:0",
            "l4h:1:1:claim:１",
            "l4h:1:1:claim:+1",
            "l4h:1:1:claim:1 ",
            "l4h:1:1:claim:1@0",
            "l4h:1:1:claim:1@",
            "l4h:1:1:claim:1@2@3",
            "l4h:1:1:claim:1:2",
        ] {
            assert!(ResearchId::parse(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn decimal_successor_carries_without_machine_integer_conversion() {
        for (input, expected) in [
            ("9", "10"),
            ("999999", "1000000"),
            ("9007199254740991", "9007199254740992"),
            ("9223372036854775807", "9223372036854775808"),
            (
                "9999999999999999999999999999999999999999",
                "10000000000000000000000000000000000000000",
            ),
        ] {
            assert_eq!(successor(input).as_deref(), Some(expected));
        }
        for invalid in ["", "0", "01", "1.2", " 1"] {
            assert_eq!(successor(invalid), None);
        }
    }

    #[tokio::test]
    #[ignore = "requires TEST_MONGODB_URI"]
    async fn independent_streams_recover_pending_reservations_and_keep_their_budget() {
        let env = [
            (
                "MONGODB_URI".into(),
                std::env::var("TEST_MONGODB_URI").unwrap(),
            ),
            (
                "MONGODB_DATABASE".into(),
                format!(
                    "rust_research_allocator_{}",
                    mongodb::bson::oid::ObjectId::new()
                ),
            ),
        ]
        .into();
        let store = Store::new(&env).await.unwrap();
        let counters = store.durable_collection("researchIdCounters");
        counters
            .insert_one(doc! {
                "_id": {"namespace": "1.2", "kind": "claim"},
                "last": "1",
                "pending": "interrupted",
            })
            .await
            .unwrap();
        let restarted = Store::new(&env).await.unwrap();
        let (other_request, replay, other_namespace, other_kind) = tokio::join!(
            allocate(&store, "1.2", "claim", "other"),
            allocate(&restarted, "1.2", "claim", "interrupted"),
            allocate(&store, "1.3", "claim", "other"),
            allocate(&store, "1.2", "formal", "other"),
        );
        assert_eq!(other_request.unwrap(), "l4h:1:1.2:claim:2");
        assert_eq!(replay.unwrap(), "l4h:1:1.2:claim:1");
        assert_eq!(other_namespace.unwrap(), "l4h:1:1.3:claim:1");
        assert_eq!(other_kind.unwrap(), "l4h:1:1.2:formal:1");
        let replay = allocate(&restarted, "1.2", "claim", "interrupted")
            .await
            .unwrap();
        assert_eq!(replay, "l4h:1:1.2:claim:1");

        let namespace = format!("1.{}", "2".repeat(MAX_NAMESPACE_BYTES - 2));
        assert_eq!(
            allocate(&store, &namespace, "formal", "first")
                .await
                .unwrap()
                .len(),
            MAX_ID_BYTES - 2
        );
        for n in 2..=9 {
            allocate(&store, &namespace, "formal", &n.to_string())
                .await
                .unwrap();
        }
        assert_eq!(
            allocate(&store, &namespace, "formal", "overflow")
                .await
                .unwrap_err()
                .1,
            "research_id_budget_exhausted",
        );
        assert!(allocate(&store, &namespace, "formal", "first")
            .await
            .is_ok());
        assert_eq!(
            allocate(&store, "1.3", "formal", "other").await.unwrap(),
            "l4h:1:1.3:formal:1"
        );

        store.db.drop().await.unwrap();
    }
}
