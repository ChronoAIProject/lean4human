use super::*;
use mongodb::bson::{doc, Document};

const IDENTITY: &str = "/api/auth/github/identity";
const START: &str = "/api/auth/github/start?lang=zh";
const CALLBACK: &str = "/api/auth/github/callback";

#[tokio::test]
async fn github_browser_authorization_boundaries() {
    let app = Application::new(defaults(), &settings()).await.unwrap();
    let mut session = browser(&app, "ada", None);
    let empty = HeaderMap::new();
    expect(&app, M::GET, IDENTITY, &empty, Value::Null, 401).await;
    expect(&app, M::POST, START, &empty, Value::Null, 401).await;
    expect(&app, M::DELETE, IDENTITY, &empty, Value::Null, 401).await;
    assert_eq!(
        expect(&app, M::POST, START, &session, Value::Null, 503).await["error"],
        "github_binding_unavailable"
    );
    session.insert("origin", "https://other.test".parse().unwrap());
    expect(&app, M::POST, START, &session, Value::Null, 403).await;
    expect(&app, M::DELETE, IDENTITY, &session, Value::Null, 403).await;
    session.insert("x-chrono-expected-subject", "other".parse().unwrap());
    expect(&app, M::DELETE, IDENTITY, &session, Value::Null, 409).await;
    session.insert("authorization", "Bearer invalid".parse().unwrap());
    expect(&app, M::GET, IDENTITY, &session, Value::Null, 401).await;
    expect(&app, M::HEAD, CALLBACK, &empty, Value::Null, 405).await;

    let spec = expect(&app, M::GET, "/api/openapi.json", &empty, Value::Null, 200).await;
    let discovery = expect(
        &app,
        M::GET,
        "/api/nyxid/openapi.json",
        &empty,
        Value::Null,
        200,
    )
    .await;
    for (path, method) in [
        (IDENTITY, "get"),
        (IDENTITY, "delete"),
        ("/api/auth/github/start", "post"),
        (CALLBACK, "get"),
    ] {
        assert_eq!(
            spec["paths"][path][method]["security"],
            json!([{"BrowserSession": []}])
        );
        assert!(discovery["paths"].get(path).is_none());
    }
    assert!(spec["components"]["schemas"]["GitHubIdentity"]["properties"]["githubId"].is_object());

    let b = app.browser.as_ref().unwrap();
    let old_cookie = b.seal(
        "session",
        json!({"user": {"subject":"ada","name":null}, "grant":null}),
        now() + 600,
    );
    let mut legacy = browser(&app, "ada", None);
    legacy.insert(
        "cookie",
        format!("__Host-chrono-session={old_cookie}")
            .parse()
            .unwrap(),
    );
    assert_eq!(
        expect(
            &app,
            M::GET,
            "/api/auth/nyxid/session",
            &legacy,
            Value::Null,
            200
        )
        .await["user"]["subject"],
        "ada"
    );
    assert_eq!(
        expect(&app, M::GET, IDENTITY, &legacy, Value::Null, 401).await["error"],
        "reauthentication_required"
    );
}

#[derive(Default)]
struct ProviderCalls {
    challenges: Mutex<HashMap<String, String>>,
    exchanged: std::sync::atomic::AtomicUsize,
    redirected: std::sync::atomic::AtomicUsize,
}

async fn github_app() -> (App, MockServer, Arc<ProviderCalls>) {
    use std::sync::atomic::Ordering::SeqCst;

    let calls = Arc::new(ProviderCalls::default());
    let provider = MockServer::start(
        Router::new().route("/login/oauth/access_token", post({
            let calls = calls.clone();
            move |headers: HeaderMap, Form(form): Form<HashMap<String, String>>| {
                let calls = calls.clone();
                async move {
                    let code = &form["code"];
                    calls.exchanged.fetch_add(1, SeqCst);
                    assert_eq!(headers["accept"], "application/json");
                    assert_eq!(form["client_id"], "github-app-client");
                    assert_eq!(form["client_secret"], "github-app-test-secret");
                    assert_eq!(form["redirect_uri"], format!("{ORIGIN}{CALLBACK}"));
                    let expected = calls.challenges.lock().unwrap().remove(code).unwrap();
                    assert_eq!(sha256(&form["code_verifier"]), expected);
                    let token = Json(json!({"token_type":"bearer", "access_token":format!("fixture-{code}"), "refresh_token":"fixture-refresh"}));
                    if code == "redirect-token" {
                        return (StatusCode::TEMPORARY_REDIRECT, [("location", "/redirected")], token).into_response();
                    }
                    token.into_response()
                }
            }
        }))
        .route("/user", get(|headers: HeaderMap| async move {
            assert_eq!(headers["user-agent"], "lean4human");
            assert_eq!(headers["accept"], "application/vnd.github+json");
            let token = headers["authorization"].to_str().unwrap();
            let code = token.strip_prefix("Bearer fixture-").unwrap();
            if code == "non-numeric-id" {
                return Json(json!({"id":"9007199254740993", "login":"wrong-id-type"})).into_response();
            }
            let id = if code == "other-account" { 777 } else { 9_007_199_254_740_993_u64 };
            let login = if code == "rename" { "new-login" } else { "original" };
            let user = Json(json!({"id":id, "login":login, "email":"unused@example.test"}));
            if code == "redirect-user" {
                return (StatusCode::TEMPORARY_REDIRECT, [("location", "/redirected")], user).into_response();
            }
            user.into_response()
        }))
        .route("/redirected", axum::routing::any({
            let calls = calls.clone();
            move || {
                let calls = calls.clone();
                async move {
                    calls.redirected.fetch_add(1, SeqCst);
                    StatusCode::BAD_REQUEST
                }
            }
        }))
    ).await;
    let mut env = settings();
    env.extend([
        ("GITHUB_APP_CLIENT_ID".into(), "github-app-client".into()),
        (
            "GITHUB_APP_CLIENT_SECRET".into(),
            "github-app-test-secret".into(),
        ),
        (
            "MONGODB_URI".into(),
            std::env::var("TEST_MONGODB_URI").unwrap(),
        ),
        (
            "MONGODB_DATABASE".into(),
            format!("github_test_{}", ObjectId::new()),
        ),
    ]);
    let mut app = Application::new(defaults(), &env).await.unwrap();
    Arc::get_mut(&mut app)
        .unwrap()
        .github
        .mock_provider(&provider.url);
    (app, provider, calls)
}

async fn github_start(app: &App, session: &HeaderMap, calls: &ProviderCalls, code: &str) -> String {
    let result = expect(app, M::POST, START, session, Value::Null, 200).await;
    let url = Url::parse(result["authorizeUrl"].as_str().unwrap()).unwrap();
    assert_eq!(url.origin().ascii_serialization(), "https://github.com");
    assert_eq!(url.path(), "/login/oauth/authorize");
    let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(query["client_id"], "github-app-client");
    assert_eq!(query["redirect_uri"], format!("{ORIGIN}{CALLBACK}"));
    assert_eq!(query["code_challenge_method"], "S256");
    assert!(!query.contains_key("scope"));
    calls
        .challenges
        .lock()
        .unwrap()
        .insert(code.into(), query["code_challenge"].clone());
    query["state"].clone()
}

async fn github_callback(app: &App, browser: &HeaderMap, state: &str, parameter: &str) -> String {
    let mut headers = browser.clone();
    headers.remove("origin");
    let (status, headers, _) = call(
        app,
        M::GET,
        &format!("{CALLBACK}?state={state}&{parameter}"),
        headers,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::FOUND);
    assert_eq!(headers["cache-control"], "no-store");
    assert_eq!(headers["referrer-policy"], "no-referrer");
    headers["location"].to_str().unwrap().to_owned()
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn github_callback_requires_the_original_session_and_consumes_state_once() {
    use std::sync::atomic::Ordering::SeqCst;

    let (app, _provider, calls) = github_app().await;
    let ada = browser(&app, "ada", None);
    let renewed = browser(&app, "ada", None);
    let other = browser(&app, "other", None);
    let state = github_start(&app, &ada, &calls, "same-flow").await;
    for wrong in [&other, &renewed, &HeaderMap::new()] {
        assert_eq!(
            github_callback(&app, wrong, &state, "code=same-flow").await,
            "/en/?github=failed#account"
        );
    }
    let mut foreign = ada.clone();
    foreign.insert("origin", "https://elsewhere.test".parse().unwrap());
    let (_, response, _) = call(
        &app,
        M::GET,
        &format!("{CALLBACK}?state={state}&code=same-flow"),
        foreign,
        Value::Null,
    )
    .await;
    assert_eq!(response["location"], "/en/?github=failed#account");
    assert_eq!(calls.exchanged.load(SeqCst), 0);

    let (a, b) = tokio::join!(
        github_callback(&app, &ada, &state, "code=same-flow"),
        github_callback(&app, &ada, &state, "code=same-flow"),
    );
    assert_eq!(
        std::collections::BTreeSet::from([a.as_str(), b.as_str()]),
        std::collections::BTreeSet::from([
            "/zh/?github=linked#account",
            "/en/?github=failed#account",
        ])
    );
    assert_eq!(calls.exchanged.load(SeqCst), 1);

    let cancelled = github_start(&app, &ada, &calls, "cancelled").await;
    assert_eq!(
        github_callback(&app, &ada, &cancelled, "error=access_denied").await,
        "/zh/?github=cancelled#account"
    );
    assert_eq!(
        github_callback(&app, &ada, &cancelled, "code=cancelled").await,
        "/en/?github=failed#account"
    );

    let expired = github_start(&app, &ada, &calls, "expired").await;
    app.store
        .db
        .collection::<Document>("githubOAuthStates")
        .update_one(
            doc! {"_id":sha256(&expired)},
            doc! {"$set":{"expiresAt": mongodb::bson::DateTime::from_millis(1)}},
        )
        .await
        .unwrap();
    assert_eq!(
        github_callback(&app, &ada, &expired, "code=expired").await,
        "/en/?github=failed#account"
    );
    assert_eq!(calls.exchanged.load(SeqCst), 1);
    let malformed = github_start(&app, &renewed, &calls, "non-numeric-id").await;
    assert_eq!(
        github_callback(&app, &renewed, &malformed, "code=non-numeric-id").await,
        "/zh/?github=failed#account"
    );
    assert_eq!(
        github_callback(&app, &renewed, &malformed, "code=non-numeric-id").await,
        "/en/?github=failed#account"
    );
    assert_eq!(calls.exchanged.load(SeqCst), 2);

    for code in ["redirect-token", "redirect-user"] {
        let state = github_start(&app, &ada, &calls, code).await;
        assert_eq!(
            github_callback(&app, &ada, &state, &format!("code={code}")).await,
            "/zh/?github=failed#account"
        );
    }
    assert_eq!(calls.redirected.load(SeqCst), 0);
    app.store.db.drop().await.unwrap();
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn github_binding_preserves_both_unique_owners_and_updates_the_same_id() {
    let (app, _provider, calls) = github_app().await;
    let first = browser(&app, "one", None);
    let second = browser(&app, "two", None);
    let first_state = github_start(&app, &first, &calls, "first").await;
    let second_state = github_start(&app, &second, &calls, "second").await;
    assert_eq!(
        expect(&app, M::GET, IDENTITY, &first, Value::Null, 200).await,
        json!({"enabled":true, "identity":null})
    );
    let (a, b) = tokio::join!(
        github_callback(&app, &first, &first_state, "code=first"),
        github_callback(&app, &second, &second_state, "code=second"),
    );
    let (winner, loser, subject) = if a.ends_with("linked#account") {
        assert_eq!(b, "/zh/?github=conflict#account");
        (&first, &second, "one")
    } else {
        assert_eq!(a, "/zh/?github=conflict#account");
        assert_eq!(b, "/zh/?github=linked#account");
        (&second, &first, "two")
    };
    let mapping = |login| json!({"githubId":"9007199254740993","login":login});
    assert_eq!(
        expect(&app, M::GET, IDENTITY, winner, Value::Null, 200).await["identity"],
        mapping("original")
    );
    assert_eq!(
        expect(&app, M::GET, IDENTITY, loser, Value::Null, 200).await["identity"],
        Value::Null
    );

    let rename_state = github_start(&app, winner, &calls, "rename").await;
    assert_eq!(
        github_callback(&app, winner, &rename_state, "code=rename").await,
        "/zh/?github=linked#account"
    );
    let other_state = github_start(&app, winner, &calls, "other-account").await;
    assert_eq!(
        github_callback(&app, winner, &other_state, "code=other-account").await,
        "/zh/?github=conflict#account"
    );

    let fresh = browser(&app, subject, None);
    assert_eq!(
        expect(&app, M::GET, IDENTITY, &fresh, Value::Null, 200).await["identity"],
        mapping("new-login")
    );
    let row = app
        .store
        .db
        .collection::<Document>("githubIdentities")
        .find_one(doc! {})
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.len(), 5);
    assert_eq!(row.get_str("issuer").unwrap(), "https://issuer.test");
    assert_eq!(row.get_str("subject").unwrap(), subject);
    assert_eq!(row.get_str("githubId").unwrap(), "9007199254740993");
    assert_eq!(row.get_str("login").unwrap(), "new-login");

    expect(&app, M::DELETE, IDENTITY, loser, Value::Null, 204).await;
    assert_eq!(
        expect(&app, M::GET, IDENTITY, &fresh, Value::Null, 200).await["identity"],
        mapping("new-login")
    );
    expect(&app, M::DELETE, IDENTITY, &fresh, Value::Null, 204).await;
    assert_eq!(
        expect(&app, M::GET, IDENTITY, winner, Value::Null, 200).await["identity"],
        Value::Null
    );
    let new_owner = github_start(&app, loser, &calls, "transfer").await;
    assert_eq!(
        github_callback(&app, loser, &new_owner, "code=transfer").await,
        "/zh/?github=linked#account"
    );
    app.store.db.drop().await.unwrap();
}
