use super::*;
use mongodb::{
    bson::{doc, oid::ObjectId, Document},
    error::{ErrorKind, WriteFailure},
    options::{
        Acknowledgment, ClientOptions, CollectionOptions, IndexOptions, ReadConcern,
        ReturnDocument, WriteConcern,
    },
    Client, Collection, Database, IndexModel,
};
use tokio::sync::OnceCell;

const PROBLEMS: &str = "proofProblems";
pub(crate) const PROOF_DUE_INDEX: &str = "proof_receipt_due";
const ID_UNAVAILABLE: ApiError =
    ApiError(StatusCode::SERVICE_UNAVAILABLE, "problem_id_unavailable");
const PROBLEM_ID_PREFIX: &str = "problemIdPrefix";

pub struct Store {
    pub db: Database,
    threads: OnceCell<Collection<Document>>,
    grants: OnceCell<Collection<Document>>,
    problems: OnceCell<Collection<Document>>,
    proof_attempts: OnceCell<Collection<Document>>,
    proof_records: OnceCell<Collection<proofs::ProofRecord>>,
}
impl Store {
    pub async fn new(env: &Settings) -> std::result::Result<Self, Box<dyn Error>> {
        let mut opts = ClientOptions::parse(
            env.get("MONGODB_URI")
                .map(String::as_str)
                .unwrap_or("mongodb://127.0.0.1:27018/chrono_app"),
        )
        .await?;
        opts.server_selection_timeout = Some(Duration::from_millis(3500));
        opts.max_pool_size = Some(8);
        opts.max_idle_time = Some(Duration::from_secs(60));
        let client = Client::with_options(opts)?;
        let db = env
            .get("MONGODB_DATABASE")
            .map(|name| client.database(name))
            .or_else(|| client.default_database())
            .unwrap_or_else(|| client.database("chrono_app"));
        Ok(Self {
            db,
            threads: OnceCell::new(),
            grants: OnceCell::new(),
            problems: OnceCell::new(),
            proof_attempts: OnceCell::new(),
            proof_records: OnceCell::new(),
        })
    }
    pub async fn problems(&self) -> Result<&Collection<Document>> {
        self.problems
            .get_or_try_init(|| async {
                let problems = self.durable_collection(PROBLEMS);
                problems
                    .create_index(
                        IndexModel::builder()
                            .keys(doc! {"number": 1})
                            .options(
                                IndexOptions::builder()
                                    .name("proof_problem_number".to_owned())
                                    .unique(true)
                                    .partial_filter_expression(doc! {"number": {"$exists": true}})
                                    .build(),
                            )
                            .build(),
                    )
                    .await?;
                // A case-folded name match always shares the same immutable prefix.
                // Keep the full ID indexed for exact public lookup.
                let indexes = [
                    ("problemId", "proof_problem_id"),
                    (PROBLEM_ID_PREFIX, "proof_problem_id_prefix"),
                ]
                .map(|(field, name)| {
                    IndexModel::builder()
                        .keys(doc! {field: 1})
                        .options(
                            IndexOptions::builder()
                                .name(name.to_owned())
                                .unique(true)
                                .partial_filter_expression(doc! {field: {"$type": "string"}})
                                .build(),
                        )
                        .build()
                });
                problems.create_indexes(indexes).await?;
                Ok(problems)
            })
            .await
    }

    pub async fn freeze_problem(
        &self,
        id: ObjectId,
        slug: &str,
        filter: Document,
        mut publication: Document,
    ) -> Result<Option<Document>> {
        let problems = self.problems().await?;
        for (name, prefix) in problem_ids::candidates(id, slug) {
            publication.insert("problemId", name);
            publication.insert(PROBLEM_ID_PREFIX, prefix);
            match problems
                .find_one_and_update(filter.clone(), doc! {"$set": &publication})
                .return_document(ReturnDocument::After)
                .await
            {
                Ok(updated) => return Ok(updated),
                Err(error) => match error.kind.as_ref() {
                    // Only the two identity keys change among the unique indexes.
                    ErrorKind::Command(error) if error.code == 11000 => continue,
                    ErrorKind::Write(WriteFailure::WriteError(error)) if error.code == 11000 => {
                        continue
                    }
                    _ => return Err(error.into()),
                },
            }
        }
        // The longest suffix and timestamp together identify this ObjectId.
        Err(ID_UNAVAILABLE)
    }

    fn durable_collection(&self, name: &str) -> Collection<Document> {
        let concern = WriteConcern::builder()
            .w(Acknowledgment::Majority)
            .journal(true)
            .build();
        self.db.collection_with_options(
            name,
            CollectionOptions::builder()
                .write_concern(concern)
                .read_concern(ReadConcern::majority())
                .build(),
        )
    }
    pub async fn threads(&self) -> Result<&Collection<Document>> {
        self.threads
            .get_or_try_init(|| async {
                let coll = self.db.collection("discussionThreads");
                let indexes = [
                    ("public_feed", doc! {"visibility":1,"_id":-1}),
                    ("owner_feed", doc! {"ownerType":1,"ownerId":1,"_id":-1}),
                ]
                .map(|(name, keys)| {
                    IndexModel::builder()
                        .keys(keys)
                        .options(IndexOptions::builder().name(name.to_owned()).build())
                        .build()
                });
                coll.create_indexes(indexes).await?;
                Ok(coll)
            })
            .await
    }
    pub async fn grants(&self) -> Result<&Collection<Document>> {
        self.grants
            .get_or_try_init(|| async {
                let coll = self.db.collection("discussionOAuthGrants");
                coll.create_index(
                    IndexModel::builder()
                        .keys(doc! {"expiresAt":1})
                        .options(IndexOptions::builder().expire_after(Duration::ZERO).build())
                        .build(),
                )
                .await?;
                Ok(coll)
            })
            .await
    }

    pub async fn proof_attempts(&self) -> Result<&Collection<Document>> {
        self.proof_attempts
            .get_or_try_init(|| async {
                let coll = self.durable_collection("proofWorkflowAttempts");
                coll.create_indexes([
                    IndexModel::builder()
                        .keys(doc! {"expiresAt": 1})
                        .options(IndexOptions::builder().expire_after(Duration::ZERO).build())
                        .build(),
                    IndexModel::builder()
                        .keys(doc! {"receiptDueAt": 1})
                        .options(
                            IndexOptions::builder()
                                .name(PROOF_DUE_INDEX.to_owned())
                                .sparse(true)
                                .build(),
                        )
                        .build(),
                ])
                .await?;
                Ok(coll)
            })
            .await
    }

    pub async fn proof_records(&self) -> Result<&Collection<proofs::ProofRecord>> {
        self.proof_records
            .get_or_try_init(|| async {
                let coll = self.db.collection("proofRecords");
                coll.create_index(
                    IndexModel::builder()
                        .keys(doc! {"repositoryId": 1, "targetDigest": 1, "proofSha": 1})
                        .options(IndexOptions::builder().unique(true).build())
                        .build(),
                )
                .await?;
                Ok(coll)
            })
            .await
    }

    pub async fn insert_verified_proof(
        &self,
        mut binding: Document,
        evidence: Document,
    ) -> Result<()> {
        self.proof_records().await?;
        let collection = self.durable_collection("proofRecords");
        let key = doc! {
            "repositoryId": binding.get_str("repositoryId").expect("proof repository"),
            "targetDigest": binding.get_str("targetDigest").expect("proof target"),
            "proofSha": evidence.get_str("proofSha").expect("verified commit"),
        };
        binding.insert(
            "verdict",
            evidence.get_str("verdict").expect("verified verdict"),
        );
        let mut record = evidence;
        record.extend(binding.clone());
        let fields: Document = binding
            .keys()
            .map(|name| (name.clone(), 1_i32.into()))
            .collect();
        // One fixed solution commit has one verdict. Preserve its first citation,
        // and verify the existing record before treating a retry as published.
        let saved = collection
            .find_one_and_update(key, doc! {"$setOnInsert": record})
            .upsert(true)
            .return_document(ReturnDocument::After)
            .projection(fields)
            .await?;
        if saved.is_some_and(|saved| binding.iter().all(|(name, v)| saved.get(name) == Some(v))) {
            Ok(())
        } else {
            Err(CHANGED)
        }
    }
}
