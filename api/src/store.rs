use super::*;
use mongodb::{
    bson::{doc, Document},
    options::{
        Acknowledgment, ClientOptions, CollectionOptions, IndexOptions, ReadConcern, WriteConcern,
    },
    Client, Collection, Database, IndexModel,
};
use std::future::IntoFuture;
use tokio::sync::OnceCell;

const PROBLEM_SEQUENCE: &str = "proofProblems";

pub struct Store {
    pub db: Database,
    threads: OnceCell<Collection<Document>>,
    grants: OnceCell<Collection<Document>>,
    problems: OnceCell<Collection<Document>>,
    proof_attempts: OnceCell<Collection<Document>>,
    proof_records: OnceCell<Collection<proofs::ProofRecord>>,
    source_negative_records: OnceCell<Collection<Document>>,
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
            source_negative_records: OnceCell::new(),
        })
    }
    pub async fn problems(&self) -> Result<&Collection<Document>> {
        self.problems
            .get_or_try_init(|| async {
                let problems = self.durable_collection(PROBLEM_SEQUENCE);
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
                problems
                    .create_index(
                        IndexModel::builder()
                            .keys(doc! {"sourceDelivery.externalKey": 1})
                            .options(
                                IndexOptions::builder()
                                    .unique(true)
                                    .partial_filter_expression(
                                        doc! {"sourceDelivery.externalKey": {"$exists": true}},
                                    )
                                    .name("proof_problem_source_delivery".to_owned())
                                    .build(),
                            )
                            .build(),
                    )
                    .await?;
                for field in ["researchId", "formalVersionId"] {
                    problems
                        .create_index(
                            IndexModel::builder()
                                .keys(doc! {field: 1})
                                .options(
                                    IndexOptions::builder()
                                        .unique(true)
                                        .partial_filter_expression(doc! {field: {"$exists": true}})
                                        .build(),
                                )
                                .build(),
                        )
                        .await?;
                }
                Ok(problems)
            })
            .await
    }

    pub(crate) async fn legacy_problem_floor(&self) -> Result<i64> {
        let problems = self.problems().await?;
        let counters = self.durable_collection("proofCounters");
        let (highest, counter) = tokio::try_join!(
            problems
                .find_one(doc! {"number": {"$exists": true, "$gt": 0_i64}, "researchId": {"$exists": false}})
                .sort(doc! {"number": -1})
                .projection(doc! {"number": 1})
                .into_future(),
            // Reserve through the last legacy allocation atomically. An older replica
            // can finish a publication it already numbered, but cannot allocate
            // another number after this write. Keep the actual cutover waterline.
            counters.find_one_and_update(doc! {"_id": PROBLEM_SEQUENCE}, vec![doc! {"$set": {
                "researchCutoverFloor": {"$ifNull": ["$researchCutoverFloor", "$last", 0_i64]},
                "last": i64::MAX
            }}]).upsert(true).return_document(mongodb::options::ReturnDocument::After).into_future()
        )?;
        let read = |row: Option<Document>, field| match row {
            Some(row) => row
                .get_i64(field)
                .map_err(|_| ApiError(StatusCode::INTERNAL_SERVER_ERROR, "invalid_problem_data")),
            None => Ok(0),
        };
        Ok(read(highest, "number")?
            .max(read(counter, "researchCutoverFloor")?)
            .max(0))
    }

    pub(crate) fn durable_collection(&self, name: &str) -> Collection<Document> {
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
                coll.create_index(
                    IndexModel::builder()
                        .keys(doc! {"expiresAt": 1})
                        .options(IndexOptions::builder().expire_after(Duration::ZERO).build())
                        .build(),
                )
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

    pub async fn source_negative_records(&self) -> Result<&Collection<Document>> {
        self.source_negative_records
            .get_or_try_init(|| async {
                let collection = self.durable_collection("sourceNegativeProofRecords");
                collection.create_index(IndexModel::builder()
                .keys(doc! {"repositoryId": 1, "targetDigest": 1, "proofSha": 1, "verdict": 1})
                .options(IndexOptions::builder().unique(true).build()).build()).await?;
                Ok(collection)
            })
            .await
    }

    pub async fn insert_source_negative_proof(
        &self,
        mut binding: Document,
        evidence: Document,
    ) -> Result<()> {
        let key = doc! {
            "repositoryId": binding.get_str("repositoryId").expect("proof repository"),
            "targetDigest": binding.get_str("targetDigest").expect("proof target"),
            "proofSha": evidence.get_str("proofSha").expect("verified commit"),
            "verdict": evidence.get_str("verdict").expect("verified outcome"),
        };
        binding.extend(evidence);
        self.source_negative_records()
            .await?
            .update_one(key, doc! {"$setOnInsert": binding})
            .upsert(true)
            .await?;
        Ok(())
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
        binding.extend(evidence);
        collection
            .update_one(key, doc! {"$setOnInsert": binding})
            .upsert(true)
            .await?;
        Ok(())
    }
}
