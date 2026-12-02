use super::*;

const PROOF_REPLAY: &str =
    "/api/v1/admin/problems/L4H-20261201-235959-CDEF-AddZero/proof-attempts/2/1/replay";
const PUBLISHER_OPERATIONS: [(&str, &str, &str); 8] = [
    (PROBLEMS, "get", "listAdminProblems"),
    (PROBLEMS, "post", "createProblemDraft"),
    ("/api/v1/admin/problems/{id}", "get", "readAdminProblem"),
    ("/api/v1/admin/problems/{id}", "put", "saveProblemDraft"),
    (
        "/api/v1/admin/problems/{id}/publish",
        "post",
        "publishProblem",
    ),
    (
        "/api/v1/admin/problems/{id}/recover",
        "post",
        "recoverProblemPublication",
    ),
    (
        "/api/v1/admin/problems/{id}/metadata",
        "patch",
        "editProblemMetadata",
    ),
    (
        "/api/v1/admin/problems/{problemId}/proof-attempts/{run}/{attempt}/replay",
        "post",
        "replayProofAttempt",
    ),
];

#[tokio::test]
async fn publishing_discovery_requires_authorization() {
    let mut env = settings();
    env.insert("L4H_PUBLISHER_ORG_ID".into(), "publisher".into());
    let app = Application::new(defaults(), &env).await.unwrap();
    for (method, path) in [
        (M::GET, PROBLEMS),
        (M::POST, PROBLEMS),
        (
            M::POST,
            "/api/v1/admin/problems/000000000000000000000001/publish",
        ),
        (
            M::POST,
            "/api/v1/admin/problems/000000000000000000000001/recover",
        ),
        (M::POST, PROOF_REPLAY),
    ] {
        expect(&app, method, path, &HeaderMap::new(), json!({}), 401).await;
    }
    let full = expect(
        &app,
        M::GET,
        "/api/openapi.json",
        &HeaderMap::new(),
        Value::Null,
        200,
    )
    .await;
    assert!(full["paths"]
        .as_object()
        .unwrap()
        .values()
        .any(|path| path["get"]["operationId"] == "getProofProblem"));
    for schema in ["AdminProblemSummary", "AdminProblem"] {
        let schema = &full["components"]["schemas"][schema];
        assert_eq!(schema["properties"]["problemId"]["readOnly"], true);
        assert!(schema["properties"].get("number").is_none());
        assert!(!schema["required"]
            .as_array()
            .unwrap()
            .contains(&json!("number")));
    }
    assert_eq!(
        full["paths"]["/api/v1/problems/{problemId}"]["get"]["operationId"],
        "getProofProblem"
    );
    assert!(full["components"]["responses"]["AdminProblemUnavailable"].is_object());
    let discovery = expect(
        &app,
        M::GET,
        "/api/nyxid/openapi.json",
        &HeaderMap::new(),
        Value::Null,
        200,
    )
    .await;
    let proxy_security = json!([
        {"NyxIDProxy": [], "NyxIDDelegation": []},
        {"NyxIDProxy": [], "NyxIDForwardedBearer": []}
    ]);
    let mut full_security = proxy_security.clone();
    full_security
        .as_array_mut()
        .unwrap()
        .push(json!({"BrowserSession": []}));
    for (path, method, operation) in PUBLISHER_OPERATIONS {
        assert_eq!(
            full["paths"][path][method]["security"], full_security,
            "{operation}"
        );
        assert_eq!(discovery["paths"][path][method]["operationId"], operation);
        assert_eq!(
            discovery["paths"][path][method]["security"], proxy_security,
            "{operation}"
        );
    }
    let schemes = &full["components"]["securitySchemes"];
    assert_eq!(
        schemes["NyxIDDelegation"]["name"],
        "X-NyxID-Delegation-Token"
    );
    assert_eq!(schemes["NyxIDForwardedBearer"]["scheme"], "bearer");
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn publisher_rejects_proxy_credentials_that_do_not_prove_the_current_admin() {
    let role = Arc::new(Mutex::new("admin"));
    let upstream = MockServer::start(
        Router::new()
            .route("/keys", get(jwks))
            .route(
                "/api/v1/users/me/authorization",
                get(|h: HeaderMap| async move {
                    let (id, active) = match h["authorization"].to_str().unwrap() {
                        "Bearer delegated" => ("agent-user", true),
                        "Bearer other-subject" => ("browser-admin", true),
                        "Bearer inactive" => ("agent-user", false),
                        "Bearer expired" => return StatusCode::UNAUTHORIZED.into_response(),
                        "Bearer missing-scope" => return StatusCode::FORBIDDEN.into_response(),
                        _ => panic!("unexpected account lookup"),
                    };
                    Json(json!({"id": id, "is_active": active})).into_response()
                }),
            )
            .route(
                "/oauth/userinfo",
                get(|h: HeaderMap| async move {
                    let sub = match h["authorization"].to_str().unwrap() {
                        "Bearer forwarded" => "agent-user",
                        "Bearer browser-token" => "browser-admin",
                        _ => panic!("unexpected userinfo lookup"),
                    };
                    Json(json!({"sub": sub}))
                }),
            )
            .route(
                "/api/v1/orgs/publisher/authorization",
                get({
                    let role = role.clone();
                    move |h: HeaderMap| {
                        let role = *role.lock().unwrap();
                        async move {
                            let (id, role) = match h["authorization"].to_str().unwrap() {
                                "Bearer delegated" if role == "removed" => {
                                    return StatusCode::NOT_FOUND.into_response();
                                }
                                "Bearer delegated" if role == "unavailable" => {
                                    return StatusCode::BAD_GATEWAY.into_response();
                                }
                                "Bearer delegated" if role == "other-org" => ("other", "admin"),
                                "Bearer delegated" => ("publisher", role),
                                "Bearer forwarded" | "Bearer browser-token" => {
                                    ("publisher", "admin")
                                }
                                _ => panic!("unexpected organization lookup"),
                            };
                            Json(json!({"id": id, "your_role": role})).into_response()
                        }
                    }
                }),
            ),
    )
    .await;
    let mut env = settings();
    enable_proxy(&mut env);
    env.insert("L4H_PUBLISHER_ORG_ID".into(), "publisher".into());
    env.insert(
        "MONGODB_URI".into(),
        std::env::var("TEST_MONGODB_URI").unwrap(),
    );
    env.insert(
        "MONGODB_DATABASE".into(),
        format!("rust_publisher_auth_{}", ObjectId::new()),
    );
    let mut app = Application::new(defaults(), &env).await.unwrap();
    let state = Arc::get_mut(&mut app).unwrap();
    state.org_base = upstream.url.clone();
    state
        .identity
        .test_key_url(upstream.url.join("keys").unwrap());
    let b = app.browser.as_ref().unwrap();
    let expires = now() + 600;
    app.store
        .grants()
        .await
        .unwrap()
        .insert_one(doc! {
            "_id": "browser-grant", "subject": "browser-admin",
            "ciphertext": b.seal("grant:browser-admin:browser-grant", "browser-token", expires),
            "expiresAt": DateTime::from_millis(expires as i64 * 1000)
        })
        .await
        .unwrap();
    let browser_headers = browser(&app, "browser-admin", Some("browser-grant".into()));
    expect(&app, M::GET, PROBLEMS, &browser_headers, Value::Null, 200).await;

    let denied = [
        (M::GET, PROBLEMS.to_owned()),
        (M::POST, PROBLEMS.to_owned()),
        (M::GET, format!("{PROBLEMS}/000000000000000000000001")),
        (M::PUT, format!("{PROBLEMS}/000000000000000000000001")),
        (
            M::POST,
            format!("{PROBLEMS}/000000000000000000000001/publish"),
        ),
        (
            M::POST,
            format!("{PROBLEMS}/000000000000000000000001/recover"),
        ),
        (
            M::PATCH,
            format!("{PROBLEMS}/000000000000000000000001/metadata"),
        ),
        (M::POST, PROOF_REPLAY.to_owned()),
    ];
    for non_admin in ["member", "viewer", "removed"] {
        *role.lock().unwrap() = non_admin;
        for (method, path) in &denied {
            let mut h = browser_headers.clone();
            h.extend(agent("agent-user", Some("delegated")));
            h.insert("authorization", "Bearer browser-token".parse().unwrap());
            expect(&app, method.clone(), path, &h, json!({}), 403).await;
        }
    }
    for bad_role in ["other-org", "unavailable"] {
        *role.lock().unwrap() = bad_role;
        let h = agent("agent-user", Some("delegated"));
        expect(&app, M::GET, PROBLEMS, &h, Value::Null, 503).await;
    }
    *role.lock().unwrap() = "admin";
    for token in [
        None,
        Some("other-subject"),
        Some("inactive"),
        Some("expired"),
        Some("missing-scope"),
        Some("bad token"),
    ] {
        let mut h = browser_headers.clone();
        h.extend(agent("agent-user", token));
        expect(&app, M::POST, PROBLEMS, &h, fixture("Denied"), 401).await;
    }
    let mut h = browser_headers.clone();
    h.insert("authorization", "Bearer browser-token".parse().unwrap());
    expect(&app, M::GET, PROBLEMS, &h, Value::Null, 401).await;
    h.remove("authorization");
    h.insert("x-nyxid-delegation-token", "delegated".parse().unwrap());
    expect(&app, M::GET, PROBLEMS, &h, Value::Null, 401).await;
    h.insert("x-nyxid-identity-token", "forged".parse().unwrap());
    expect(&app, M::GET, PROBLEMS, &h, Value::Null, 401).await;
    h.extend(agent("agent-user", Some("delegated")));
    h.append("x-nyxid-delegation-token", "other-subject".parse().unwrap());
    expect(&app, M::GET, PROBLEMS, &h, Value::Null, 401).await;
    let mut h = agent("agent-user", Some("other-subject"));
    h.insert("authorization", "Bearer forwarded".parse().unwrap());
    expect(&app, M::GET, PROBLEMS, &h, Value::Null, 401).await;
    let mut h = agent("agent-user", None);
    h.insert("authorization", "Bearer browser-token".parse().unwrap());
    expect(&app, M::GET, PROBLEMS, &h, Value::Null, 401).await;
    let mut h = agent("agent-user", Some("delegated"));
    h.insert("x-chrono-expected-subject", "agent-user".parse().unwrap());
    expect(&app, M::GET, PROBLEMS, &h, Value::Null, 409).await;

    let mut h = agent("agent-user", None);
    h.insert("authorization", "Bearer forwarded".parse().unwrap());
    expect(&app, M::GET, PROBLEMS, &h, Value::Null, 200).await;
    let h = agent("agent-user", Some("delegated"));
    assert_eq!(
        expect(&app, M::GET, PROBLEMS, &h, Value::Null, 200).await,
        json!({"problems": [], "nextCursor": null})
    );
    expect(&app, M::POST, PROBLEMS, &h, fixture("Replay"), 401).await;
    let h = agent("agent-user", Some("delegated"));
    expect(&app, M::POST, PROOF_REPLAY, &h, Value::Null, 404).await;
    for retired in ["1", "L4H-000001"] {
        let h = agent("agent-user", Some("delegated"));
        let path = format!("{PROBLEMS}/{retired}/proof-attempts/2/1/replay");
        let result = expect(&app, M::POST, &path, &h, Value::Null, 400).await;
        assert_eq!(result["error"], "invalid_proof_attempt");
    }
    let h = agent("agent-user", Some("delegated"));
    assert_eq!(
        expect(
            &app,
            M::GET,
            "/api/v1/discussions/context",
            &h,
            Value::Null,
            200
        )
        .await["organizationsError"],
        "organization_sign_in_required"
    );
    app.store.db.drop().await.unwrap();
}
