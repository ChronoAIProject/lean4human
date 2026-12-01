use super::*;
use mongodb::{
    bson::{doc, Document},
    options::{ClientOptions, IndexOptions},
    Client, Collection, Database, IndexModel,
};
use tokio::sync::OnceCell;

pub struct Store {
    pub db: Database,
    threads: OnceCell<Collection<Document>>,
    grants: OnceCell<Collection<Document>>,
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
            proof_attempts: OnceCell::new(),
            proof_records: OnceCell::new(),
        })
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
                let coll = self.db.collection("proofWorkflowAttempts");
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
}
