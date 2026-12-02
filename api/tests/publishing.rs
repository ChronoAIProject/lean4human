use super::*;

#[path = "publisher_auth.rs"]
mod publisher_auth;

const PROBLEMS: &str = "/api/v1/admin/problems";

fn fixture(title: &str) -> Value {
    json!({
        "title": title,
        "statement": "$d(t_1+t_2)=d(t_1)+d(t_2)$ at fixed velocity.",
        "source": "Original formulation.\n",
        "assumptions": "Fixed velocity.",
        "leanStatement": "  theorem displacement (v t₁ t₂ : Int) : v * (t₁ + t₂) = v * t₁ + v * t₂ := Int.mul_add v t₁ t₂\n",
        "subjects": [" Physics ", "数学", "Physics"],
        "references": [
            {"citation": "arXiv:2401.12345v2", "url": "https://arxiv.org/abs/2401.12345v2", "locator": "Thm. 2"},
            {"citation": "Shannon, 1948", "locator": "§ 3"}
        ],
    })
}

async fn publish_revision(a: &App, h: &HeaderMap, path: &str, revision: i64, status: u16) -> Value {
    expect(a, M::POST, path, h, json!({"revision": revision}), status).await
}

fn enable_proxy(env: &mut Settings) {
    env.extend(
        [
            ("NYXID_SERVICE_ID", "service"),
            ("NYXID_JWT_ISSUER", "https://id.example"),
            ("NYXID_JWKS_URL", "https://id.example/keys"),
            ("NYXID_JWT_AUDIENCE", "portal"),
        ]
        .map(|(key, value)| (key.into(), value.into())),
    );
}

fn agent(subject: &str, delegation: Option<&str>) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(
        "x-nyxid-identity-token",
        signed(&json!({
            "iss": "https://id.example", "aud": "portal", "sub": subject,
            "nyx_service_id": "service", "iat": now(), "exp": now() + 60,
            "jti": ObjectId::new().to_hex()
        }))
        .parse()
        .unwrap(),
    );
    if let Some(token) = delegation {
        h.insert("x-nyxid-delegation-token", token.parse().unwrap());
    }
    h
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn publishing_checks_live_role_and_persists_one_frozen_publication_per_draft() {
    let role = Arc::new(Mutex::new(Some("admin")));
    let routes = Router::new()
        .route(
            "/oauth/userinfo",
            get(|headers: HeaderMap| async move {
                let subject = match headers["authorization"].to_str().unwrap() {
                    "Bearer test-publisher" => "publisher-user",
                    "Bearer test-other-admin" => "other-user",
                    _ => panic!("unexpected organization test credential"),
                };
                Json(json!({"sub": subject}))
            }),
        )
        .route(
            "/api/v1/orgs/other/authorization",
            get(|| async { Json(json!({"id": "other", "your_role": "admin"})) }),
        )
        .route(
            "/api/v1/orgs/publisher/authorization",
            get({
                let role = role.clone();
                move |headers: HeaderMap| {
                    let role = *role.lock().unwrap();
                    async move {
                        if headers["authorization"] == "Bearer test-other-admin" || role.is_none() {
                            return StatusCode::FORBIDDEN.into_response();
                        }
                        Json(json!({"id": "publisher", "your_role": role})).into_response()
                    }
                }
            }),
        );
    let srv = MockServer::start(routes).await;

    let mut env = settings();
    env.insert(
        "MONGODB_URI".into(),
        std::env::var("TEST_MONGODB_URI").unwrap(),
    );
    env.insert(
        "MONGODB_DATABASE".into(),
        format!("rust_publishing_test_{}", ObjectId::new()),
    );
    env.insert(
        "NYXID_OAUTH_DISCOVERY_URL".into(),
        "https://identity.example/.well-known/openid-configuration".into(),
    );
    env.insert("L4H_PUBLISHER_ORG_ID".into(), "publisher".into());
    let connect = || async {
        let mut app = Application::new(defaults(), &env).await.unwrap();
        Arc::get_mut(&mut app).unwrap().org_base = srv.url.clone();
        app
    };
    let app = connect().await;
    let b = app.browser.as_ref().unwrap();
    let expires = now() + 600;
    for (subject, id, token) in [
        ("publisher-user", "grant1", "test-publisher"),
        ("other-user", "grant2", "test-other-admin"),
    ] {
        app.store
            .grants()
            .await
            .unwrap()
            .insert_one(doc! {
                "_id": id, "subject": subject,
                "ciphertext": b.seal(&format!("grant:{subject}:{id}"), token, expires),
                "expiresAt": DateTime::from_millis(expires as i64 * 1000)
            })
            .await
            .unwrap();
    }
    let mut headers = browser(&app, "publisher-user", Some("grant1".into()));
    headers.insert(
        "x-chrono-expected-subject",
        "publisher-user".parse().unwrap(),
    );
    let other = browser(&app, "other-user", Some("grant2".into()));
    expect(
        &app,
        M::POST,
        PROBLEMS,
        &other,
        fixture("Unauthorized"),
        403,
    )
    .await;
    *role.lock().unwrap() = Some("member");
    expect(
        &app,
        M::POST,
        PROBLEMS,
        &headers,
        fixture("Unauthorized"),
        403,
    )
    .await;
    let mut wrong_origin = headers.clone();
    wrong_origin.insert("origin", "https://other.example".parse().unwrap());
    *role.lock().unwrap() = Some("admin");
    expect(
        &app,
        M::POST,
        PROBLEMS,
        &wrong_origin,
        fixture("Unauthorized"),
        403,
    )
    .await;
    let mut wrong_subject = headers.clone();
    wrong_subject.insert("x-chrono-expected-subject", "other-user".parse().unwrap());
    expect(
        &app,
        M::POST,
        PROBLEMS,
        &wrong_subject,
        fixture("Wrong account"),
        409,
    )
    .await;
    let mut proxy = headers.clone();
    proxy.insert(
        "x-nyxid-identity-token",
        "not-a-browser-session".parse().unwrap(),
    );
    assert_eq!(
        expect(&app, M::POST, PROBLEMS, &proxy, fixture("Proxy"), 503).await,
        json!({"error": "identity_not_configured"})
    );

    let mut forged = fixture("Override");
    forged["number"] = json!("L4H-000001");
    expect(&app, M::POST, PROBLEMS, &headers, forged, 400).await;
    let mut unsafe_reference = fixture("Reference");
    unsafe_reference["references"][0]["url"] = json!("javascript:alert(1)");
    expect(&app, M::POST, PROBLEMS, &headers, unsafe_reference, 400).await;
    let incomplete = expect(
        &app,
        M::POST,
        PROBLEMS,
        &headers,
        json!({"title": "Incomplete draft"}),
        201,
    )
    .await;
    let incomplete_path = format!("{PROBLEMS}/{}/publish", incomplete["id"].as_str().unwrap());
    publish_revision(&app, &headers, &incomplete_path, 1, 400).await;

    let first = expect(
        &app,
        M::POST,
        PROBLEMS,
        &headers,
        fixture("Displacement"),
        201,
    )
    .await;
    let second = expect(&app, M::POST, PROBLEMS, &headers, json!({
        "title": "Sorting preserves length", "statement": "Sorting preserves a list’s length.",
        "leanStatement": "def preservedLength (input output : List Nat) : Prop := input.Perm output → input.length = output.length", "subjects": ["Computer Science"],
    }), 201).await;
    assert_eq!(first["stage"], "draft");
    assert!(first["number"].is_null());
    assert_eq!(first["content"]["subjects"], json!(["Physics", "数学"]));
    assert_eq!(
        first["content"]["leanStatement"],
        fixture("")["leanStatement"]
    );
    let first_id = ObjectId::parse_str(first["id"].as_str().unwrap()).unwrap();
    let collection = app.store.problems().await.unwrap();
    let stored = collection
        .find_one(doc! {"_id": first_id})
        .await
        .unwrap()
        .unwrap();
    assert!(!stored.contains_key("number"));

    let first_path = format!("{PROBLEMS}/{first_id}");
    let first_publish = format!("{first_path}/publish");
    let recover_path = format!("{first_path}/recover");
    let unpublished = expect(&app, M::POST, &recover_path, &headers, Value::Null, 409).await;
    assert_eq!(unpublished["error"], "problem_not_published");
    let second_publish = format!("{PROBLEMS}/{}/publish", second["id"].as_str().unwrap());
    assert_eq!(
        expect(&app, M::GET, &first_path, &headers, Value::Null, 200).await,
        first
    );
    let mut content = fixture("Displacement, revised");
    content["assumptions"] = json!("Constant velocity and one dimension.");
    let revised = expect(
        &app,
        M::PUT,
        &first_path,
        &headers,
        json!({"revision": 1, "content": content}),
        200,
    )
    .await;
    assert_eq!(revised["revision"], 2);
    publish_revision(&app, &headers, &first_publish, 1, 409).await;
    expect(
        &app,
        M::POST,
        &first_publish,
        &headers,
        json!({"revision": 2, "number": "L4H-000001"}),
        400,
    )
    .await;
    *role.lock().unwrap() = Some("member");
    publish_revision(&app, &headers, &first_publish, 2, 403).await;
    *role.lock().unwrap() = None;
    publish_revision(&app, &headers, &first_publish, 2, 403).await;
    *role.lock().unwrap() = Some("admin");
    app.store
        .db
        .collection::<mongodb::bson::Document>("proofCounters")
        .update_one(
            doc! {"_id": "proofProblems"},
            doc! {"$set": {"last": 999_998_i64}},
        )
        .upsert(true)
        .await
        .unwrap();

    let replica = connect().await;
    let (published, duplicate, different) = tokio::join!(
        publish_revision(&app, &headers, &first_publish, 2, 200),
        publish_revision(&replica, &headers, &first_publish, 2, 200),
        publish_revision(&replica, &headers, &second_publish, 1, 200),
    );
    assert_eq!(published["number"], duplicate["number"]);
    assert_eq!(published["researchId"], duplicate["researchId"]);
    assert_eq!(published["formalVersionId"], duplicate["formalVersionId"]);
    assert_ne!(published["number"], different["number"]);
    let published = expect(&app, M::GET, &first_path, &headers, Value::Null, 200).await;
    assert_eq!(published["stage"], "failed");
    assert_eq!(
        published["provisioning"]["errorCode"],
        "github_app_not_configured"
    );
    // A still-serving binary using the former find-and-increment contract
    // cannot take a serial that the new root stream may issue.
    let retired = app
        .store
        .db
        .collection::<mongodb::bson::Document>("proofCounters")
        .find_one_and_update(
            doc! {"_id": "proofProblems", "last": {"$lt": i64::MAX}},
            doc! {"$inc": {"last": 1_i64}},
        )
        .await
        .unwrap();
    assert!(retired.is_none());
    let numbers = [
        published["number"].as_str().unwrap(),
        different["number"].as_str().unwrap(),
    ];
    assert!(numbers.iter().any(|n| n.len() > "L4H-999999".len()));
    assert_eq!(
        collection
            .count_documents(doc! {"stage": "failed"})
            .await
            .unwrap(),
        2
    );

    let stored = collection
        .find_one(doc! {"_id": first_id})
        .await
        .unwrap()
        .unwrap();
    assert!(stored.get_i64("number").unwrap() >= 999_999);
    assert_eq!(stored.get_i64("publishedRevision").unwrap(), 2);
    assert_eq!(stored.get_str("publishedBy").unwrap(), "publisher-user");
    let frozen = stored.get_document("frozen").unwrap().clone();
    for key in [
        "title",
        "statement",
        "source",
        "assumptions",
        "leanStatement",
    ] {
        assert_eq!(frozen.get_str(key).unwrap(), revised["content"][key]);
    }
    assert!(!stored.contains_key("repository"));
    assert!(!stored.contains_key("target"));
    assert_eq!(stored.get_array("references").unwrap().len(), 2);

    let anonymous = HeaderMap::new();
    let public_list = "/api/v1/problems?status=all";
    let public_subjects = "/api/v1/problems/subjects";
    let public_path = format!("/api/v1/problems/{}", stored.get_i64("number").unwrap());
    let queued = expect(&app, M::GET, public_list, &anonymous, Value::Null, 200).await;
    assert_eq!(queued["problems"], json!([]));
    let subjects = expect(&app, M::GET, public_subjects, &anonymous, Value::Null, 200).await;
    assert_eq!(subjects["subjects"], json!([]));
    expect(&app, M::GET, &public_path, &anonymous, Value::Null, 404).await;

    // Model the downstream worker having bound the repo and target.
    let repository =
        doc! {"id": "9007199254740999", "url": "https://github.com/lean4human/problem"};
    let target = doc! {"id": "proof", "digest": "digest", "baselineSha": "a".repeat(40), "sourcePath": "Target.lean", "proofPath": "Proof.lean"};
    collection
        .update_one(
            doc! {"_id": first_id},
            doc! {"$set": {
                "repository": &repository, "target": &target, "stage": "ready",
                "statement": "A stale copy of the statement",
            }},
        )
        .await
        .unwrap();
    let listed = expect(
        &app,
        M::GET,
        "/api/v1/problems?subject=Physics",
        &anonymous,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(listed["problems"].as_array().unwrap().len(), 1);
    assert_eq!(
        listed["problems"][0]["subjects"],
        revised["content"]["subjects"]
    );
    let original_detail = expect(&app, M::GET, &public_path, &anonymous, Value::Null, 200).await;
    assert_eq!(
        original_detail["references"],
        revised["content"]["references"]
    );
    assert_eq!(
        original_detail["number"],
        stored.get_i64("number").unwrap().to_string()
    );
    assert_eq!(original_detail["repository"]["id"], "9007199254740999");
    assert_eq!(original_detail["target"]["baselineSha"], "a".repeat(40));
    assert!(original_detail.get("publishedBy").is_none());
    let meta_path = format!("{first_path}/metadata");
    expect(
        &app,
        M::PUT,
        &first_path,
        &headers,
        json!({"revision": 2, "content": fixture("Overwrite")}),
        409,
    )
    .await;
    expect(&app, M::PATCH, &meta_path, &headers, json!({
        "revision": 2, "title": "Overwrite", "subjects": [], "references": [], "leanStatement": "Changed"
    }), 400).await;
    let long_subject = format!("{} + & = # ? %", "A".repeat(180));
    let mut subject_names = vec![long_subject, "Mathematical Physics".to_owned()];
    subject_names.extend(
        "甲乙丙丁戊己庚辛"
            .chars()
            .map(|suffix| format!("{}{suffix}", "学".repeat(63))),
    );
    let edited = expect(
        &app,
        M::PATCH,
        &meta_path,
        &headers,
        json!({
            "revision": 2, "title": "Displacement (corrected)", "subjects": subject_names,
            "references": [{"citation": "arXiv:2401.12345v3", "locator": "Thm. 4"}]
        }),
        200,
    )
    .await;
    assert_eq!(edited["number"], published["number"]);
    assert_eq!(edited["revision"], 3);
    assert_eq!(edited["content"]["source"], revised["content"]["source"]);
    assert_eq!(
        edited["content"]["references"][0]["citation"],
        "arXiv:2401.12345v3"
    );
    let detail = expect(&app, M::GET, &public_path, &anonymous, Value::Null, 200).await;
    for key in ["number", "target", "repository", "status"] {
        assert_eq!(detail[key], original_detail[key]);
    }
    for key in ["statement", "source", "assumptions", "leanStatement"] {
        assert_eq!(detail[key], frozen.get_str(key).unwrap());
    }
    for key in ["title", "subjects", "references"] {
        assert_eq!(detail[key], edited["content"][key]);
    }
    assert_eq!(detail["subjects"], json!(subject_names));
    let subjects = expect(&app, M::GET, public_subjects, &anonymous, Value::Null, 200).await;
    assert!(subjects["subjects"]
        .as_array()
        .unwrap()
        .contains(&json!(subject_names[0])));
    let subject_path = |names: &[String]| {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query.append_pair("status", "all");
        for name in names {
            query.append_pair("subject", name);
        }
        format!("/api/v1/problems?{}", query.finish())
    };
    for names in [
        &subject_names[..1],
        &subject_names[..2],
        &subject_names[2..],
    ] {
        let path = subject_path(names);
        let page = expect(&app, M::GET, &path, &anonymous, Value::Null, 200).await;
        assert_eq!(page["problems"].as_array().unwrap().len(), 1);
        assert_eq!(page["problems"][0]["number"], original_detail["number"]);
    }
    let legacy_subject = "🧮".repeat(80);
    let path = subject_path(&[subject_names[0].clone(), legacy_subject]);
    let page = expect(&app, M::GET, &path, &anonymous, Value::Null, 200).await;
    assert_eq!(page["problems"][0]["number"], original_detail["number"]);
    let oversized = "A".repeat(193);
    for names in [&subject_names[1..], std::slice::from_ref(&oversized)] {
        let bad = expect(
            &app,
            M::GET,
            &subject_path(names),
            &anonymous,
            Value::Null,
            400,
        )
        .await;
        assert_eq!(bad["error"], "invalid_catalog_query");
    }
    let former_subject = expect(
        &app,
        M::GET,
        "/api/v1/problems?status=all&subject=Physics",
        &anonymous,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(former_subject["problems"], json!([]));
    let stored = collection
        .find_one(doc! {"_id": first_id})
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.get_document("frozen").unwrap(), &frozen);
    assert_eq!(stored.get_document("repository").unwrap(), &repository);
    assert_eq!(stored.get_document("target").unwrap(), &target);
    assert_eq!(
        app.store
            .db
            .collection::<mongodb::bson::Document>("proofRecords")
            .count_documents(doc! {})
            .await
            .unwrap(),
        0
    );
    drop(app);
    drop(replica);

    let restarted = connect().await;
    assert_eq!(
        publish_revision(&restarted, &headers, &first_publish, 2, 200).await,
        edited
    );
    assert_eq!(
        publish_revision(&restarted, &headers, &second_publish, 1, 200).await,
        different
    );
    publish_revision(&restarted, &headers, &first_publish, 3, 409).await;
    let recovered = expect(
        &restarted,
        M::POST,
        &recover_path,
        &headers,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(recovered, edited);
    let no_origin = {
        let mut headers = headers.clone();
        headers.remove("origin");
        headers
    };
    expect(
        &restarted,
        M::POST,
        &recover_path,
        &no_origin,
        Value::Null,
        403,
    )
    .await;
    *role.lock().unwrap() = Some("member");
    expect(
        &restarted,
        M::POST,
        &recover_path,
        &headers,
        Value::Null,
        403,
    )
    .await;
    *role.lock().unwrap() = Some("admin");
    let visible = expect(&restarted, M::GET, PROBLEMS, &headers, Value::Null, 200).await;
    assert_eq!(visible["problems"].as_array().unwrap().len(), 3);
    let legacy = ObjectId::new();
    restarted.store.problems().await.unwrap().insert_one(doc! {
        "_id": legacy, "number": 1_i64, "stage": "ready", "title": "Legacy",
        "statement": "Example", "source": "A book, page 3", "assumptions": "", "leanStatement": "True",
        "repository": &repository, "target": &target,
    }).await.unwrap();
    let legacy_path = format!("{PROBLEMS}/{legacy}");
    let read = expect(&restarted, M::GET, &legacy_path, &headers, Value::Null, 200).await;
    assert_eq!(read["content"]["subjects"], json!([]));
    assert_eq!(read["content"]["references"], json!([]));
    let public_legacy = expect(
        &restarted,
        M::GET,
        "/api/v1/problems/1",
        &anonymous,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(public_legacy["source"], "A book, page 3");
    assert_eq!(public_legacy["references"], json!([]));
    let corrected = expect(&restarted, M::PATCH, &format!("{legacy_path}/metadata"), &headers, json!({
        "revision": 0, "title": "Legacy", "subjects": ["Mathematics"], "references": [{"citation": "A book", "locator": "page 3"}]
    }), 200).await;
    assert_eq!(corrected["number"], "L4H-000001");
    assert_eq!(corrected["researchId"], "l4h:1:1:claim:1");
    assert_eq!(corrected["formalVersionId"], "l4h:1:1:formal:1@1");
    assert_eq!(corrected["content"]["source"], "A book, page 3");
    let second_id = ObjectId::parse_str(second["id"].as_str().unwrap()).unwrap();
    restarted.store.problems().await.unwrap().update_one(doc! {"_id": second_id}, doc! {"$set": {
        "stage": "failed",
        "provisioning": {"step": "preparing", "error": {"code": "template_not_enabled", "httpStatus": 422}},
    }}).await.unwrap();
    let failed = expect(
        &restarted,
        M::GET,
        &format!("{PROBLEMS}/{second_id}"),
        &headers,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(failed["stage"], "failed");
    assert_eq!(failed["number"], different["number"]);
    assert_eq!(
        failed["provisioning"],
        json!({"step": "preparing", "errorCode": "template_not_enabled", "httpStatus": 422, "requestId": null})
    );
    restarted.store.db.drop().await.unwrap();
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn admin_routes_recover_one_repository_after_an_interrupted_publish() {
    admin_publication(true).await;
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn publisher_callback_admits_an_agent_publication_to_the_anonymous_catalog() {
    admin_publication(false).await;
}

async fn admin_publication(interrupt_creation: bool) {
    use crate::provisioning::tests as github;
    use github::target_tests::{BOUND, STATEMENT};
    use tokio::sync::Mutex as AsyncMutex;

    let gate = Arc::new(github::Gate::default());
    let github_state = Arc::new(AsyncMutex::new(if interrupt_creation {
        github::Mock::interrupted_creation(gate.clone())
    } else {
        github::Mock::default()
    }));
    let upstream = MockServer::start(
        Router::new()
            .route("/keys", get(jwks))
            .route(
                "/api/v1/users/me/authorization",
                get(|h: HeaderMap| async move {
                    assert_eq!(h["authorization"], "Bearer agent-admin");
                    Json(json!({"id": "agent-publisher", "is_active": true}))
                }),
            )
            .route(
                "/oauth/userinfo",
                get(|| async { Json(json!({"sub": "publisher-user"})) }),
            )
            .route(
                "/api/v1/orgs/publisher/authorization",
                get(|| async { Json(json!({"id": "publisher", "your_role": "admin"})) }),
            )
            .fallback_service(
                Router::new()
                    .fallback(github::mock_github)
                    .with_state(github_state.clone()),
            ),
    )
    .await;
    let mut env = settings();
    enable_proxy(&mut env);
    env.extend(github::settings());
    env.insert(
        "GITHUB_WEBHOOK_SECRET".into(),
        "test-app-webhook-key".into(),
    );
    env.insert(
        "MONGODB_URI".into(),
        std::env::var("TEST_MONGODB_URI").unwrap(),
    );
    env.insert(
        "MONGODB_DATABASE".into(),
        format!("rust_publish_http_{}", ObjectId::new()),
    );
    env.insert("L4H_PUBLISHER_ORG_ID".into(), "publisher".into());
    let connect = || async {
        let mut app = Application::new(defaults(), &env).await.unwrap();
        let state = Arc::get_mut(&mut app).unwrap();
        state.org_base = upstream.url.clone();
        state
            .identity
            .test_key_url(upstream.url.join("keys").unwrap());
        state
            .problem_provisioner
            .set_test_origin(upstream.url.clone());
        app
    };
    let app = connect().await;
    let b = app.browser.as_ref().unwrap();
    let expires = now() + 600;
    app.store
        .grants()
        .await
        .unwrap()
        .insert_one(doc! {
            "_id": "publish-grant", "subject": "publisher-user",
            "ciphertext": b.seal("grant:publisher-user:publish-grant", "test-admin", expires),
            "expiresAt": DateTime::from_millis(expires as i64 * 1000)
        })
        .await
        .unwrap();
    let mut h = browser(&app, "publisher-user", Some("publish-grant".into()));
    h.insert(
        "x-chrono-expected-subject",
        "publisher-user".parse().unwrap(),
    );
    let mut content = fixture("Adding zero");
    content["statement"] = json!(STATEMENT);
    content["source"] = json!("Original formulation.\n");
    content["assumptions"] = json!("n is a natural number.");
    content["leanInputKind"] = json!("proposition");
    content["leanStatement"] = json!("∀ n : Nat, n + 0 = n");
    if interrupt_creation {
        content["references"] = json!([]);
    }
    let lean_file =
        "import Mathlib\n\ndef wishpool_target_prop : Prop := (\n∀ n : Nat, n + 0 = n\n)\n";
    let publish_agent = || agent("agent-publisher", Some("agent-admin"));
    let draft_headers = if interrupt_creation {
        h.clone()
    } else {
        publish_agent()
    };
    let draft = expect(
        &app,
        M::POST,
        PROBLEMS,
        &draft_headers,
        content.clone(),
        201,
    )
    .await;
    let id = draft["id"].as_str().unwrap();
    let path = format!("{PROBLEMS}/{id}");
    let publish = format!("{path}/publish");
    let recover = format!("{path}/recover");
    let public = format!("/api/v1/problems/{}", github::NUMBER);
    let revision = if interrupt_creation {
        1
    } else {
        let saved = expect(
            &app,
            M::PUT,
            &path,
            &publish_agent(),
            json!({"revision": draft["revision"], "content": content}),
            200,
        )
        .await;
        assert_eq!(
            expect(&app, M::GET, &path, &publish_agent(), Value::Null, 200).await,
            saved
        );
        assert_eq!(
            expect(&app, M::GET, PROBLEMS, &publish_agent(), Value::Null, 200).await["problems"][0]
                ["id"],
            id
        );
        saved["revision"].as_i64().unwrap()
    };
    expect(&app, M::POST, &recover, &h, Value::Null, 409).await;
    let mut wrong_origin = h.clone();
    wrong_origin.insert("origin", "https://other.example".parse().unwrap());
    expect(&app, M::POST, &recover, &wrong_origin, Value::Null, 403).await;
    let event = publisher_completed(github::REPOSITORY);
    let secret = &env["GITHUB_REPOSITORY_WEBHOOK_SECRET"];
    assert_eq!(deliver(&app, &event, secret).await, 204);
    let mut saved_draft = draft.clone();
    saved_draft["revision"] = json!(revision);
    assert_eq!(
        expect(&app, M::GET, &path, &h, Value::Null, 200).await,
        saved_draft
    );
    assert_eq!(github_state.lock().await.generate_calls, 0);

    app.store
        .db
        .collection::<mongodb::bson::Document>("proofCounters")
        .update_one(
            doc! {"_id": "proofProblems"},
            doc! {"$set": {"last": (github::NUMBER - 1)}},
        )
        .upsert(true)
        .await
        .unwrap();
    let published = if interrupt_creation {
        let replica = connect().await;
        let first = publish_revision(&app, &h, &publish, 1, 200);
        let concurrent = async {
            tokio::time::timeout(Duration::from_secs(5), gate.submitted.notified())
                .await
                .unwrap();
            let duplicate = publish_revision(&replica, &h, &publish, 1, 200).await;
            assert_eq!(duplicate["id"], id);
            assert_eq!(duplicate["number"], format!("L4H-{:06}", github::NUMBER));
            assert_eq!(duplicate["provisioning"]["step"], "creating_repository");
            let too_early = expect(&replica, M::POST, &recover, &h, Value::Null, 200).await;
            assert_eq!(
                too_early["provisioning"]["errorCode"],
                "creation_unconfirmed"
            );
            assert_eq!(github_state.lock().await.generate_calls, 1);
            gate.release.notify_one();
        };
        let (failed, ()) = tokio::join!(first, concurrent);
        assert_eq!(failed["stage"], "failed");
        assert_eq!(failed["provisioning"]["errorCode"], "creation_unconfirmed");
        assert_eq!(failed["repository"], Value::Null);
        failed
    } else {
        publish_revision(&app, &publish_agent(), &publish, revision, 200).await
    };
    assert_eq!(published["id"], draft["id"]);
    assert_eq!(published["number"], format!("L4H-{:06}", github::NUMBER));
    drop(app);

    let restarted = connect().await;
    let recovery_headers = if interrupt_creation {
        h.clone()
    } else {
        publish_agent()
    };
    let recovered = expect(
        &restarted,
        M::POST,
        &recover,
        &recovery_headers,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(recovered["stage"], "provisioning");
    assert_eq!(recovered["provisioning"]["step"], "awaiting_target");
    assert!(recovered["provisioning"]["errorCode"].is_null());
    assert_eq!(recovered["id"], published["id"]);
    assert_eq!(recovered["number"], published["number"]);
    assert_eq!(recovered["publishedRevision"], revision);
    assert_eq!(
        recovered["repository"]["id"],
        github::REPOSITORY.to_string()
    );
    assert_eq!(
        recovered["repository"]["url"],
        format!("https://github.com/lean4human/{}", github::NAME)
    );
    assert_eq!(
        recovered["repository"]["publicationUrl"],
        format!(
            "https://github.com/lean4human/{}/tree/{}/lean/preparation/portal-publication",
            github::NAME,
            github::target_tests::BOUND
        )
    );
    {
        let github = github_state.lock().await;
        let (readme, target) = github.target.publication();
        assert_eq!(target, lean_file.as_bytes());
        assert!(readme.contains("**Status: preparing**"));
        let manuscript = github.target.manuscript();
        assert!(manuscript.starts_with(&format!(
            "# {}\n",
            draft["content"]["title"].as_str().unwrap()
        )));
        for (heading, field) in [
            ("Title", "title"),
            ("Original statement", "statement"),
            ("Source or original work", "source"),
            ("Definitions and assumptions", "assumptions"),
        ] {
            let value = draft["content"][field].as_str().unwrap().trim_end();
            assert!(readme.contains(&format!("## {heading}\n\n    {value}\n")));
            if field != "title" {
                assert!(manuscript.contains(&format!("## {heading}\n\n{value}")));
            }
        }
    }
    assert_eq!(recovered["content"], draft["content"]);
    assert_eq!(
        expect(&restarted, M::POST, &recover, &h, Value::Null, 200).await,
        recovered
    );
    assert_eq!(
        publish_revision(&restarted, &h, &publish, revision, 200).await,
        recovered
    );
    assert_eq!(github_state.lock().await.generate_calls, 1);
    let saved = restarted
        .store
        .problems()
        .await
        .unwrap()
        .find_one(doc! {"_id": ObjectId::parse_str(id).unwrap()})
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved.get_i64("number").unwrap(), github::NUMBER);
    assert_eq!(
        saved.get_str("publishedBy").unwrap(),
        if interrupt_creation {
            "publisher-user"
        } else {
            "agent-publisher"
        }
    );
    assert_eq!(
        saved
            .get_document("frozen")
            .unwrap()
            .get_str("leanStatement")
            .unwrap(),
        draft["content"]["leanStatement"]
    );
    assert!(!saved.contains_key("target"));
    let anon = HeaderMap::new();
    assert_eq!(
        expect(
            &restarted,
            M::GET,
            "/api/v1/problems?status=all",
            &anon,
            Value::Null,
            200
        )
        .await["problems"],
        json!([])
    );
    expect(&restarted, M::GET, &public, &anon, Value::Null, 404).await;

    // An unreadable provider checkpoint must still return the stable admin record.
    restarted
        .store
        .problems()
        .await
        .unwrap()
        .update_one(
            doc! {"_id": ObjectId::parse_str(id).unwrap()},
            doc! {"$set": {"provisioning.step": "invalid_fixture_checkpoint"}},
        )
        .await
        .unwrap();
    let partial = expect(&restarted, M::POST, &recover, &h, Value::Null, 503).await;
    assert_eq!(partial["error"], "provisioning_unavailable");
    assert_eq!(partial["id"], recovered["id"]);
    assert_eq!(partial["number"], recovered["number"]);
    assert_eq!(partial["repository"], recovered["repository"]);
    restarted
        .store
        .problems()
        .await
        .unwrap()
        .update_one(
            doc! {"_id": ObjectId::parse_str(id).unwrap()},
            doc! {"$set": {"provisioning.step": "awaiting_target"}},
        )
        .await
        .unwrap();
    github_state.lock().await.target.admit(lean_file, STATEMENT);
    let ready = if interrupt_creation {
        github_state.lock().await.target.publish_elaboration();
        expect(&restarted, M::POST, &recover, &h, Value::Null, 200).await
    } else {
        let mut bad_installation = event.clone();
        bad_installation["installation"] = json!({"id":21});
        let mut fork = event.clone();
        fork["workflow_run"]["head_repository"]["id"] = json!(111);
        let mut unrelated = event.clone();
        unrelated["workflow_run"]["path"] = json!(".github/workflows/other.yml");
        let mut source_run = event.clone();
        source_run["workflow_run"]["path"] = json!(".github/workflows/paper-proof.yml");
        source_run["workflow_run"]["event"] = json!("push");
        let mut app_event = event.clone();
        app_event["installation"] = json!({"id":20});
        assert_eq!(
            deliver(&restarted, &app_event, "test-app-webhook-key").await,
            204
        );
        assert_eq!(deliver(&restarted, &event, "wrong-key").await, 401);
        for ignored in [bad_installation, fork, unrelated, source_run] {
            assert_eq!(deliver(&restarted, &ignored, secret).await, 204);
        }
        assert_eq!(github_state.lock().await.target_read_tokens, 0);

        assert_eq!(deliver(&restarted, &event, secret).await, 204);
        expect(&restarted, M::GET, &public, &anon, Value::Null, 404).await;
        {
            let mut provider = github_state.lock().await;
            provider.target.publish_elaboration();
            provider.target.invalid_publisher = true;
        }
        let mut false_workflow = event.clone();
        false_workflow["workflow_run"]["workflow_id"] = json!(19);
        assert_eq!(deliver(&restarted, &false_workflow, secret).await, 204);
        let mut old_head = event.clone();
        old_head["workflow_run"]["head_sha"] = json!(BOUND);
        assert_eq!(deliver(&restarted, &old_head, secret).await, 204);
        assert_eq!(deliver(&restarted, &event, secret).await, 204);
        {
            let mut provider = github_state.lock().await;
            provider.target.invalid_publisher = false;
            provider.target.invalid_asset = true;
        }
        assert_eq!(deliver(&restarted, &event, secret).await, 204);
        {
            let mut provider = github_state.lock().await;
            provider.target.invalid_asset = false;
            provider.target.unprotected = true;
        }
        assert_eq!(deliver(&restarted, &event, secret).await, 204);
        assert_eq!(
            expect(&restarted, M::GET, &path, &h, Value::Null, 200).await,
            recovered
        );
        expect(&restarted, M::GET, &public, &anon, Value::Null, 404).await;
        github_state.lock().await.target.unprotected = false;

        let (first, second) = tokio::join!(
            deliver(&restarted, &event, secret),
            deliver(&restarted, &event, secret),
        );
        let mut responses = [first, second];
        responses.sort_unstable();
        assert_eq!(responses, [202, 204]);
        let tokens = github_state.lock().await.target_read_tokens;
        assert_eq!(deliver(&restarted, &event, secret).await, 204);
        assert_eq!(deliver(&restarted, &old_head, secret).await, 204);
        assert_eq!(github_state.lock().await.target_read_tokens, tokens);
        expect(&restarted, M::GET, &path, &h, Value::Null, 200).await
    };
    assert_eq!(ready["stage"], "ready");
    assert_eq!(ready["id"], id);
    assert_eq!(ready["number"], recovered["number"]);
    let detail = expect(&restarted, M::GET, &public, &anon, Value::Null, 200).await;
    assert_eq!(detail["status"], "unproved");
    assert_eq!(detail["leanStatement"], draft["content"]["leanStatement"]);
    assert_eq!(detail["source"], content["source"]);
    assert_eq!(detail["references"], content["references"]);
    assert_eq!(detail["repository"]["contributionUrl"], format!(
        "https://github.com/lean4human/{}/new/main?filename=lean%2Fproofs%2Fexample%2FSolution.lean",
        github::NAME
    ));
    assert_eq!(
        detail["repository"]["sourceUrl"],
        format!(
            "https://github.com/lean4human/{}/blob/{}/lean/targets/example/Target.lean",
            github::NAME,
            detail["target"]["baselineSha"].as_str().unwrap()
        )
    );
    assert_eq!(
        expect(&restarted, M::POST, &recover, &h, Value::Null, 200).await,
        ready
    );
    let page = expect(
        &restarted,
        M::GET,
        "/api/v1/problems",
        &anon,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(page["problems"].as_array().unwrap().len(), 1);
    assert_eq!(page["problems"][0]["number"], github::NUMBER.to_string());
    assert_eq!(page["problems"][0]["status"], "unproved");
    let proved = expect(
        &restarted,
        M::GET,
        "/api/v1/problems?status=proved",
        &anon,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(proved["problems"], json!([]));
    assert_eq!(
        restarted
            .store
            .proof_attempts()
            .await
            .unwrap()
            .count_documents(doc! {})
            .await
            .unwrap(),
        0,
    );
    let provider = github_state.lock().await;
    assert_eq!(provider.generate_calls, 1);
    assert_eq!(provider.target.mutations, 1);
    assert_eq!(provider.target.tokens, 1);
    drop(provider);

    const SECOND_REPOSITORY: u64 = github::REPOSITORY + 1;
    // Reuse the provider mock for the next repository in the same catalog.
    *github_state.lock().await = github::Mock::for_repository("problem-1000000", SECOND_REPOSITORY);
    let second_statement = "For every natural number n, 0 + n = n.";
    let second_lean =
        "import Mathlib\n\ndef wishpool_target_prop : Prop := (\n∀ n : Nat, 0 + n = n\n)\n";
    let mut second_content = json!({
        "title": "Zero plus n",
        "statement": second_statement,
        "source": "Lecture notes, page 7.",
        "leanInputKind": "proposition",
        "leanStatement": "∀ n : Nat, 0 + n = n",
        "subjects": ["Mathematics"],
        "references": [],
    });
    if !interrupt_creation {
        second_content["references"] = json!([
            {"citation": "arXiv:2401.12345v2", "url": "https://arxiv.org/abs/2401.12345v2", "locator": "Thm. 3"}
        ]);
    }
    let second = expect(
        &restarted,
        M::POST,
        PROBLEMS,
        &h,
        second_content.clone(),
        201,
    )
    .await;
    let second_path = format!("{PROBLEMS}/{}", second["id"].as_str().unwrap());
    let second_published =
        publish_revision(&restarted, &h, &format!("{second_path}/publish"), 1, 200).await;
    assert_eq!(ready["number"], "L4H-999999");
    assert_eq!(second_published["number"], "L4H-1000000");
    assert_eq!(second_published["provisioning"]["step"], "awaiting_target");
    assert_eq!(
        second_published["repository"]["url"],
        "https://github.com/lean4human/problem-1000000"
    );
    assert_eq!(
        second_published["repository"]["id"],
        SECOND_REPOSITORY.to_string()
    );
    {
        let mut provider = github_state.lock().await;
        provider.target.admit(second_lean, second_statement);
        provider.target.publish_elaboration();
    }
    let second_event = publisher_completed(SECOND_REPOSITORY);
    assert_eq!(deliver(&restarted, &second_event, secret).await, 202);
    let second_detail = expect(
        &restarted,
        M::GET,
        "/api/v1/problems/1000000",
        &anon,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(second_detail["number"], "1000000");
    assert_eq!(second_detail["status"], "unproved");
    assert_eq!(second_detail["statement"], second_statement);
    assert_eq!(second_detail["source"], second_content["source"]);
    assert_eq!(second_detail["references"], second_content["references"]);
    assert_eq!(
        second_detail["repository"]["url"],
        "https://github.com/lean4human/problem-1000000"
    );
    assert_eq!(
        second_detail["repository"]["id"],
        SECOND_REPOSITORY.to_string()
    );
    let first_again = expect(&restarted, M::GET, &public, &anon, Value::Null, 200).await;
    assert_eq!(first_again, detail);
    for number in ["999999", "1000000"] {
        let page = expect(
            &restarted,
            M::GET,
            &format!("/api/v1/problems?q=L4H-{number}"),
            &anon,
            Value::Null,
            200,
        )
        .await;
        assert_eq!(page["problems"].as_array().unwrap().len(), 1);
        assert_eq!(page["problems"][0]["number"], number);
    }
    assert_eq!(github_state.lock().await.generate_calls, 1);
    if !interrupt_creation {
        let corrected = expect(
            &restarted, M::PATCH, &format!("{path}/metadata"), &publish_agent(),
            json!({"revision": ready["revision"], "title": "Adding zero on the right",
                "subjects": ready["content"]["subjects"], "references": ready["content"]["references"]}),
            200,
        ).await;
        assert_eq!(corrected["title"], "Adding zero on the right");
        assert_eq!(corrected["number"], ready["number"]);
        assert_eq!(corrected["repository"], ready["repository"]);
    }
    restarted.store.db.drop().await.unwrap();
}

fn publisher_completed(repository: u64) -> Value {
    use crate::provisioning::tests::target_tests::{ADMITTED, PUBLISHER};

    json!({
        "action":"completed", "repository":{"id":repository},
        "workflow_run":{
            "id":502, "run_attempt":1, "workflow_id":18, "path":PUBLISHER, "event":"workflow_run",
            "head_branch":"main", "head_sha":ADMITTED, "head_repository":{"id":repository},
            "repository":{"id":repository}, "status":"completed", "conclusion":"success",
        },
    })
}

async fn deliver(app: &App, event: &Value, secret: &str) -> u16 {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret.as_bytes());
    let signature = ring::hmac::sign(&key, event.to_string().as_bytes());
    let digest: String = signature
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mut headers = HeaderMap::new();
    headers.insert(
        "x-hub-signature-256",
        format!("sha256={digest}").parse().unwrap(),
    );
    headers.insert("x-github-event", "workflow_run".parse().unwrap());
    call(app, M::POST, "/api/github/webhook", headers, event.clone())
        .await
        .0
        .as_u16()
}

#[tokio::test]
async fn source_delivery_disabled_by_default() {
    let app = Application::new(defaults(), &settings()).await.unwrap();
    expect(
        &app,
        M::PUT,
        "/api/v1/source-deliveries/0000",
        &HeaderMap::new(),
        json!({}),
        403,
    )
    .await;
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn source_delivery_preserves_identity_and_frozen_evidence() {
    let keys = MockServer::start(Router::new().route("/keys", get(jwks))).await;
    let mut env = settings();
    env.extend(
        [
            ("NYXID_SERVICE_ID", "service"),
            ("NYXID_JWT_ISSUER", "https://id.example"),
            ("NYXID_JWKS_URL", "https://id.example/keys"),
            ("NYXID_JWT_AUDIENCE", "portal"),
            ("L4H_SOURCE_PUBLISHERS", r#"{"mathesis":"mathesis-agent"}"#),
            ("L4H_PUBLISHER_ORG_ID", "publisher"),
        ]
        .map(|(k, v)| (k.into(), v.into())),
    );
    env.insert(
        "MONGODB_URI".into(),
        std::env::var("TEST_MONGODB_URI").unwrap(),
    );
    env.insert(
        "MONGODB_DATABASE".into(),
        format!("source_delivery_{}", ObjectId::new()),
    );
    let connect = || async {
        let mut app = Application::new(defaults(), &env).await.unwrap();
        Arc::get_mut(&mut app)
            .unwrap()
            .identity
            .test_key_url(keys.url.join("keys").unwrap());
        app
    };
    let app = connect().await;
    let other = connect().await;
    let counters = app.store.durable_collection("proofCounters");
    counters
        .insert_one(doc! {"_id": "proofProblems", "last": i64::MAX})
        .await
        .unwrap();
    let hash = |bytes: &[u8]| {
        ring::digest::digest(&ring::digest::SHA256, bytes)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    let make = |sub: &str| {
        let mut headers = HeaderMap::new();
        headers.insert("x-nyxid-identity-token", signed(&json!({"iss":"https://id.example","aud":"portal","sub":sub,"nyx_service_id":"service","iat":now(),"exp":now()+60,"jti":ObjectId::new().to_hex()})).parse().unwrap());
        headers
    };
    let key = hash(
        json!([
            "mathesis.source-delivery.v1",
            "mathesis",
            "paper",
            "version",
            null,
            "claim",
            1
        ])
        .to_string()
        .as_bytes(),
    );
    let path = format!("/api/v1/source-deliveries/{key}");
    let content = fixture("Source-bound result");
    let digest = hash(content["leanStatement"].as_str().unwrap().as_bytes());
    let sha = "a".repeat(64);
    let packet = json!({"schema":"mathesis.source-delivery.v1", "identity":{"producer":"mathesis","workId":"paper","sourceVersion":"version","claimsRevision":null,"claimId":"claim","deliveryRevision":1},
        "content":content,"sourceEvidence":{"sourceUrl":"https://example.org/paper","archiveSha256":sha,"memberPath":"main.tex","memberSha256":sha,"sourceRevision":"version","locator":"Theorem 2","licence":"CC BY 4.0","authors":["Author"],"proposalSha256":sha,"auditSha256":sha,"targetId":"thm2","targetKind":"written-result","targetDigest":digest,"checkerRevision":"b".repeat(40),"environment":{"lean_toolchain":"leanprover/lean4:v4.35.0","mathlib_revision":"56a005855ea17e0b0958f73ec801ae140b0a1679"},"environmentFiles":{"lean-toolchain":sha,"lakefile.toml":sha,"lake-manifest.json":sha},"provenance":{"original":"immutable"}}});
    expect(&app, M::PUT, &path, &HeaderMap::new(), packet.clone(), 401).await;
    expect(&app, M::PUT, &path, &make("other"), packet.clone(), 403).await;
    let (a, b) = tokio::join!(
        call(&app, M::PUT, &path, make("mathesis-agent"), packet.clone()),
        call(
            &other,
            M::PUT,
            &path,
            make("mathesis-agent"),
            packet.clone()
        )
    );
    assert!([a.0, b.0].contains(&StatusCode::ACCEPTED));
    assert!([a.0, b.0].contains(&StatusCode::OK));
    assert_eq!(a.2, b.2);
    assert_eq!(a.2["requestDigest"], hash(packet.to_string().as_bytes()));
    assert_eq!(a.2["problem"]["stage"], "queued");
    assert_eq!(
        a.2["problem"]["researchId"],
        "l4h:1:1:claim:9223372036854775808"
    );
    assert_eq!(
        a.2["problem"]["formalVersionId"],
        "l4h:1:1:formal:9223372036854775808@1"
    );
    assert!(a.2["problem"]["number"].is_null());
    assert_eq!(
        a.2["problem"]["content"]["leanStatement"],
        packet["content"]["leanStatement"]
    );
    let read = expect(
        &other,
        M::GET,
        &path,
        &make("mathesis-agent"),
        Value::Null,
        200,
    )
    .await;
    assert_eq!(read, a.2);
    let mut changed = packet.clone();
    changed["content"]["title"] = json!("Different");
    expect(&app, M::PUT, &path, &make("mathesis-agent"), changed, 409).await;
    let row = app
        .store
        .problems()
        .await
        .unwrap()
        .find_one(doc! {"sourceDelivery.externalKey": key})
        .await
        .unwrap()
        .unwrap();
    let frozen = row
        .get_document("frozen")
        .unwrap()
        .get_document("sourceEvidence")
        .unwrap();
    assert!(!row.contains_key("number"));
    assert_eq!(
        counters
            .find_one(doc! {"_id": "proofProblems"})
            .await
            .unwrap()
            .unwrap()
            .get_i64("last")
            .unwrap(),
        i64::MAX,
    );
    assert_eq!(frozen.get_str("targetKind").unwrap(), "written-result");
    assert_eq!(frozen.get_str("targetDigest").unwrap(), digest);
    assert_eq!(
        app.store
            .problems()
            .await
            .unwrap()
            .count_documents(doc! {})
            .await
            .unwrap(),
        1
    );
    app.store.db.drop().await.unwrap();
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn source_negative_receipt_does_not_reserve_positive_proof_identity() {
    let app = mongo_app().await;
    let binding = doc! {"repositoryId":"22","targetDigest":"a".repeat(64),"targetId":"one","installationId":"33","baselineSha":"b".repeat(40)};
    let negative = doc! {"proofSha":"c".repeat(40),"verdict":"source_conflict"};
    let positive = doc! {"proofSha":"c".repeat(40),"verdict":"proved"};
    for _ in 0..2 {
        app.store
            .insert_source_negative_proof(binding.clone(), negative.clone())
            .await
            .unwrap();
        app.store
            .insert_verified_proof(binding.clone(), positive.clone())
            .await
            .unwrap();
    }
    assert_eq!(
        app.store
            .db
            .collection::<mongodb::bson::Document>("proofRecords")
            .count_documents(doc! {"verdict":"proved"})
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        app.store
            .source_negative_records()
            .await
            .unwrap()
            .count_documents(doc! {"verdict":"source_conflict"})
            .await
            .unwrap(),
        1
    );
    app.store.db.drop().await.unwrap();
}
