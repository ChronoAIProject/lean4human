use super::*;

#[path = "github.rs"]
mod github_tests;
use aws_lc_rs::{
    encoding::{AsDer, Pkcs8V1Der},
    rsa::{KeyPair, KeySize},
};
use axum::{
    body::{to_bytes, Body},
    http::Request,
    routing::get,
    Form,
};
use mongodb::bson::oid::ObjectId;
use std::sync::{LazyLock, Mutex};
use tower::ServiceExt;

const ORIGIN: &str = "https://portal.example";
static SIGNER: LazyLock<jsonwebtoken::EncodingKey> = LazyLock::new(|| {
    let key = KeyPair::generate(KeySize::Rsa2048).unwrap();
    let der: Pkcs8V1Der<'_> = key.as_der().unwrap();
    let info = pkcs8::PrivateKeyInfoRef::try_from(der.as_ref()).unwrap();
    jsonwebtoken::EncodingKey::from_rsa_der(info.private_key.as_bytes())
});
fn signed(claims: &Value) -> String {
    let mut header = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256);
    header.kid = Some("test".into());
    jsonwebtoken::encode(&header, claims, &SIGNER).unwrap()
}
fn settings() -> Settings {
    [
        ("PUBLIC_BASE_URL", ORIGIN),
        ("NYXID_OAUTH_CLIENT_ID", "client"),
        ("NYXID_OAUTH_CLIENT_SECRET", "test-client-secret"),
        ("NYXID_OAUTH_ENCRYPTION_KEY", &STANDARD.encode([7; 32])),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v.into()))
    .collect()
}
fn defaults() -> Value {
    json!({"name":" Studio ","layout":"focus","theme":"nyx"})
}
async fn call(
    app: &App,
    method: Method,
    path: &str,
    headers: HeaderMap,
    body: Value,
) -> (StatusCode, HeaderMap, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    req.headers_mut().extend(headers);
    let (parts, body) = router(app.clone()).oneshot(req).await.unwrap().into_parts();
    let bytes = to_bytes(body, 8 << 20).await.unwrap();
    (
        parts.status,
        parts.headers,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
async fn expect(
    app: &App,
    m: Method,
    path: &str,
    h: &HeaderMap,
    body: Value,
    status: u16,
) -> Value {
    let (s, _, value) = call(app, m, path, h.clone(), body).await;
    assert_eq!(s.as_u16(), status, "{path} {value}");
    value
}
use axum::http::Method;
use Method as M;
fn browser(a: &App, sub: &str, grant: Option<String>) -> HeaderMap {
    let b = a.browser.as_ref().unwrap();
    let s = Session {
        user: User {
            subject: sub.into(),
            name: None,
        },
        grant,
        issuer: Some("https://issuer.test".into()),
    };
    let mut h = HeaderMap::new();
    h.insert("origin", ORIGIN.parse().unwrap());
    h.insert(
        "cookie",
        format!(
            "__Host-chrono-session={}",
            b.seal("session", s, now() + 600)
        )
        .parse()
        .unwrap(),
    );
    h
}
async fn mongo_app() -> App {
    let uri =
        std::env::var("TEST_MONGODB_URI").expect("set TEST_MONGODB_URI for database acceptance");
    let mut e = settings();
    e.insert("MONGODB_URI".into(), uri);
    e.insert(
        "MONGODB_DATABASE".into(),
        format!("rust_api_test_{}", ObjectId::new()),
    );
    Application::new(defaults(), &e).await.unwrap()
}

#[tokio::test]
async fn nyxid_discovery_describes_proxy_calls() {
    let app = Application::new(defaults(), &Settings::new())
        .await
        .unwrap();
    let headers = HeaderMap::new();
    let doc = expect(
        &app,
        M::GET,
        "/api/nyxid/openapi.json",
        &headers,
        Value::Null,
        200,
    )
    .await;
    let paths = &doc["paths"];
    assert_eq!(paths["/api/v1/me"]["get"]["operationId"], "getMyIdentity");
    assert_eq!(paths["/api/app"]["get"]["operationId"], "getAppConfig");
    let thread = &paths["/api/v1/threads/{threadId}"];
    assert_eq!(thread["get"]["operationId"], "getDiscussionThread");
    assert_eq!(thread["parameters"][0]["name"], "threadId");
    assert_eq!(thread["get"]["security"], json!([{}, {"NyxIDProxy": []}]));
    for (path, method) in [
        ("/api/v1/threads", "post"),
        ("/api/v1/threads/{threadId}", "patch"),
        ("/api/v1/threads/{threadId}/comments", "post"),
        ("/api/v1/threads/{threadId}/comments/{commentId}", "patch"),
    ] {
        assert_eq!(paths[path][method]["security"], json!([{"NyxIDProxy": []}]));
        assert!(paths[path].get("delete").is_none());
    }
}

#[tokio::test]
async fn startup_and_public_routes() {
    let a = Application::new(defaults(), &Settings::new())
        .await
        .unwrap();
    let h = HeaderMap::new();
    for (m, path, status) in [
        (M::GET, "/api/healthz", 200),
        (M::GET, "/api/app", 200),
        (M::GET, "/api/v1/me", 503),
        (M::GET, "/api/app/nope", 404),
        (M::POST, "/api/app", 405),
        (M::POST, "/api/v1/threads", 401),
    ] {
        expect(&a, m, path, &h, Value::Null, status).await;
    }
    let cfg = expect(&a, M::GET, "/api/app", &h, Value::Null, 200).await;
    assert_eq!(
        cfg,
        json!({"name":"Studio","assistant":true,"theme":"nyx","layout":"focus"})
    );
    let doc = expect(&a, M::GET, "/api/openapi.json", &h, Value::Null, 200).await;
    assert_eq!(doc["info"]["title"], cfg["name"]);
    assert_eq!(
        doc["paths"]["/api/v1/me"]["get"]["operationId"],
        "getMyIdentity"
    );
    assert_eq!(
        doc["paths"]["/api/v1/threads"]["post"]["operationId"],
        "createDiscussionThread"
    );
    assert_eq!(
        doc["components"]["securitySchemes"]["NyxIDProxy"]["name"],
        "X-NyxID-Identity-Token"
    );
    for (field, bad) in [
        ("name", "\ntext"),
        ("name", "  "),
        ("layout", "x"),
        ("theme", "x"),
    ] {
        let mut v = defaults();
        v[field] = json!(bad);
        assert!(Application::new(v, &Settings::new()).await.is_err())
    }
    for (key, value) in [
        ("NYXID_SERVICE_ID", "incomplete"),
        ("NYXID_OAUTH_CLIENT_ID", "incomplete"),
        ("NYX_ASSISTANT_ENABLED", "maybe"),
        ("NYXID_BASE_URL", "http://external.test"),
    ] {
        assert!(
            Application::new(defaults(), &[(key.into(), value.into())].into())
                .await
                .is_err()
        )
    }
    let a = Application::new(
        defaults(),
        &[("NYX_ASSISTANT_ENABLED".into(), "false".into())].into(),
    )
    .await
    .unwrap();
    assert_eq!(serde_json::to_value(&a.config).unwrap()["assistant"], false);
    assert_eq!(
        expect(&a, M::GET, "/api/auth/nyxid/session", &h, Value::Null, 200).await,
        json!({"enabled":false,"user":null})
    );
    let (_, headers, _) = call(&a, M::GET, "/api/auth/nyxid/login?lang=zh", h, Value::Null).await;
    assert_eq!(headers["location"], "/zh/?auth=unavailable#account");
}

#[tokio::test]
async fn session_purpose_authority_expiry_and_write_origin() {
    let a = Application::new(defaults(), &settings()).await.unwrap();
    let b = a.browser.as_ref().unwrap();
    let sealed = b.seal("flow-example", "value", now() + 20);
    assert!(b.open::<String>("session", &sealed).is_none());
    assert!(b
        .open::<String>("flow-example", &b.seal("flow-example", "value", now()))
        .is_none());
    let mut h = browser(&a, "user", None);
    h.insert("x-chrono-expected-subject", "other".parse().unwrap());
    expect(&a, M::GET, "/api/auth/nyxid/session", &h, Value::Null, 409).await;
    h.insert("x-chrono-expected-subject", "user".parse().unwrap());
    h.insert("origin", "https://different.test".parse().unwrap());
    expect(&a, M::POST, "/api/auth/nyxid/logout", &h, Value::Null, 403).await;
    let (_, headers, _) = call(
        &a,
        M::GET,
        "/api/auth/nyxid/callback?state=bad",
        h,
        Value::Null,
    )
    .await;
    assert_eq!(headers["location"], "/en/?auth=failed#account");
}

struct MockServer {
    url: Url,
    task: tokio::task::JoinHandle<()>,
}
impl MockServer {
    async fn start(routes: Router) -> Self {
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}/", socket.local_addr().unwrap())).unwrap();
        let task = tokio::spawn(async move { axum::serve(socket, routes).await.unwrap() });
        Self { url, task }
    }
}
impl Drop for MockServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}
async fn jwks() -> Json<Value> {
    let mut key =
        jsonwebtoken::jwk::Jwk::from_encoding_key(&SIGNER, jsonwebtoken::Algorithm::RS256).unwrap();
    key.common.key_id = Some("test".into());
    Json(json!({"keys":[key]}))
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI and TEST_REDIS_URL"]
async fn redis_proxy_validates_signature_claims_and_single_use() {
    proxy_contract(Some(std::env::var("TEST_REDIS_URL").unwrap())).await;
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn default_proxy_validates_signature_claims_and_single_use() {
    proxy_contract(None).await;
}

async fn proxy_contract(redis_url: Option<String>) {
    let keys = MockServer::start(
        Router::new()
            .route("/keys", get(jwks))
            .route(
                "/oauth/userinfo",
                get(|| async { Json(json!({"sub":"alice"})) }),
            )
            .route(
                "/api/v1/orgs/org/authorization",
                get(|h: HeaderMap| async move {
                    let role = match h["authorization"].to_str().unwrap() {
                        "Bearer member-token" => "member",
                        "Bearer viewer-token" => "viewer",
                        _ => panic!("unexpected role credential"),
                    };
                    Json(json!({"id":"org","your_role":role}))
                }),
            ),
    )
    .await;
    let mut e: Settings = [
        ("NYXID_SERVICE_ID", "service"),
        ("NYXID_JWT_ISSUER", "https://id.example"),
        ("NYXID_JWKS_URL", "https://id.example/keys"),
        ("NYXID_JWT_AUDIENCE", "portal"),
    ]
    .map(|(k, v)| (k.into(), v.into()))
    .into();
    e.insert(
        "MONGODB_URI".into(),
        std::env::var("TEST_MONGODB_URI").unwrap(),
    );
    e.insert(
        "MONGODB_DATABASE".into(),
        format!("rust_proxy_test_{}", ObjectId::new()),
    );
    if let Some(url) = redis_url {
        e.insert("EVENT_STORE_PROVIDER".into(), "redis".into());
        e.insert("REDIS_URL".into(), url);
    }
    let replica = || async {
        let mut app = Application::new(defaults(), &e).await.unwrap();
        let state = Arc::get_mut(&mut app).unwrap();
        state.org_base = keys.url.clone();
        state.identity.test_key_url(keys.url.join("keys").unwrap());
        app
    };
    let a = replica().await;
    let b = replica().await;
    let mut claims = json!({"iss":"https://id.example","aud":"portal","sub":"alice","nyx_service_id":"service","iat":now(),"exp":now()+60,"jti":"single"});
    let make = |c: &Value| {
        let mut h = HeaderMap::new();
        h.insert("x-nyxid-identity-token", signed(c).parse().unwrap());
        h
    };
    let h = make(&claims);
    let (first, second) = tokio::join!(
        call(&b, M::GET, "/api/v1/me", h.clone(), Value::Null),
        call(&a, M::GET, "/api/v1/me", h.clone(), Value::Null)
    );
    let (accepted, replayed) = if first.0 == StatusCode::OK {
        (first, second)
    } else {
        (second, first)
    };
    assert_eq!(accepted.0, StatusCode::OK);
    assert_eq!(accepted.2, json!({"subject":"alice","serviceId":"service"}));
    assert_eq!(replayed.0, StatusCode::UNAUTHORIZED);
    assert_eq!(replayed.2, json!({"error":"invalid_identity"}));
    drop(a);
    drop(b);
    let a = replica().await;
    expect(&a, M::GET, "/api/v1/me", &h, Value::Null, 401).await;
    claims["jti"] = json!("fresh");
    for (k, v) in [
        ("exp", json!(now() - 1)),
        ("exp", json!(now() + 300)),
        ("aud", json!("elsewhere")),
        ("iss", json!("wrong")),
        ("token_type", json!("access")),
        ("nyx_service_id", json!("other")),
    ] {
        let mut c = claims.clone();
        c[k] = v;
        expect(&a, M::GET, "/api/v1/me", &make(&c), Value::Null, 401).await;
    }
    let mut malformed = make(&claims);
    let mut s = malformed["x-nyxid-identity-token"]
        .to_str()
        .unwrap()
        .to_owned();
    let i = s.rfind('.').unwrap() + 1;
    s.replace_range(i..i + 1, if &s[i..i + 1] == "A" { "B" } else { "A" });
    malformed.insert("x-nyxid-identity-token", s.parse().unwrap());
    expect(&a, M::GET, "/api/v1/me", &malformed, Value::Null, 401).await;
    let fresh = |subject: &str| {
        let mut c = claims.clone();
        c["jti"] = json!(ObjectId::new().to_hex());
        c["sub"] = json!(subject);
        make(&c)
    };
    let create = json!({"title":"Agent topic","body":"first","ownerType":"personal"});
    let first_call = fresh("alice");
    let row = expect(
        &a,
        M::POST,
        "/api/v1/threads",
        &first_call,
        create.clone(),
        201,
    )
    .await;
    expect(&a, M::POST, "/api/v1/threads", &first_call, create, 401).await;
    let thread = &row["thread"];
    assert_eq!(thread["ownerId"], "alice");
    assert_eq!(
        thread["permissions"],
        json!({"edit":true,"changeVisibility":true,"comment":true,"delete":false})
    );
    let path = format!("/api/v1/threads/{}", thread["id"].as_str().unwrap());
    let reply_path = format!("{path}/comments");
    let edit = json!({"body":"edited","expectedVisibility":"private"});
    expect(&a, M::PATCH, &path, &fresh("bob"), edit.clone(), 404).await;
    expect(&a, M::PATCH, &path, &fresh("alice"), edit.clone(), 200).await;
    let reply = expect(&a, M::POST, &reply_path, &fresh("alice"), edit.clone(), 201).await;
    let comment = &reply["comment"];
    assert_eq!(comment["permissions"], json!({"edit":true,"delete":false}));
    let comment_path = format!("{reply_path}/{}", comment["id"].as_str().unwrap());
    expect(
        &a,
        M::PATCH,
        &comment_path,
        &fresh("alice"),
        json!({"body":"revised","expectedVisibility":"private"}),
        200,
    )
    .await;
    expect(
        &a,
        M::POST,
        &reply_path,
        &fresh("alice"),
        json!({"body":"stale","expectedVisibility":"public"}),
        409,
    )
    .await;
    for target in [&path, &comment_path] {
        expect(&a, M::DELETE, target, &fresh("alice"), Value::Null, 403).await;
    }
    let readback = expect(&a, M::GET, &reply_path, &fresh("alice"), Value::Null, 200).await;
    assert_eq!(readback["comments"][0]["body"], "revised");
    let org_create =
        json!({"ownerType":"organization","orgId":"alice","title":"internal","body":"test"});
    expect(
        &a,
        M::POST,
        "/api/v1/threads",
        &fresh("alice"),
        org_create,
        403,
    )
    .await;
    let forwarded = |subject, token| {
        let mut h = fresh(subject);
        h.insert("authorization", format!("Bearer {token}").parse().unwrap());
        h
    };
    let internal =
        json!({"ownerType":"organization","orgId":"org","title":"internal","body":"text"});
    expect(
        &a,
        M::POST,
        "/api/v1/threads",
        &forwarded("alice", "member-token"),
        internal.clone(),
        201,
    )
    .await;
    expect(
        &a,
        M::POST,
        "/api/v1/threads",
        &forwarded("alice", "viewer-token"),
        internal.clone(),
        403,
    )
    .await;
    expect(
        &a,
        M::POST,
        "/api/v1/threads",
        &forwarded("bob", "member-token"),
        internal,
        401,
    )
    .await;
    a.store.db.drop().await.unwrap();
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn oidc_login_pkce_org_roles_and_logout() {
    let mut a = mongo_app().await;
    let params = Arc::new(Mutex::new(HashMap::<String, String>::new()));
    let role = Arc::new(Mutex::new("admin".to_owned()));
    let routes=Router::new().route("/keys",get(jwks)).route("/token",post({
   let params=params.clone();move|Form(form):Form<HashMap<String,String>>|{let params=params.clone();async move{
       let p=params.lock().unwrap();assert_eq!(form["client_secret"],"test-client-secret");assert_eq!(form["code"],"fixture");
       assert_eq!(B64.encode(digest::digest(&digest::SHA256,form["code_verifier"].as_bytes())),p["code_challenge"]);
       let claims=json!({"iss":"https://identity.example","aud":"client","sub":"alice","exp":now()+600,"iat":now(),"nonce":p["nonce"]});
       Json(json!({"token_type":"Bearer","access_token":"test-access","id_token":signed(&claims),"expires_in":300}))
   }}})).route("/oauth/userinfo",get(|h:HeaderMap|async move{assert_eq!(h["authorization"],"Bearer test-access");Json(json!({"sub":"alice"}))}))
   .route("/api/v1/orgs",get(||async{Json(json!({"orgs":[{"id":"org","slug":"Team","your_role":"admin"}]}))}))
   .route("/api/v1/orgs/org/authorization",get({let role=role.clone();move||{let r=role.lock().unwrap().clone();async move{if r=="revoked"{return StatusCode::FORBIDDEN.into_response()}Json(json!({"id":"org","your_role":r})).into_response()}}}));
    let srv = MockServer::start(routes).await;
    Arc::get_mut(&mut a).unwrap().org_base = srv.url.clone();
    let b = a.browser.as_ref().unwrap();
    assert!(b
        .provider
        .set(Provider {
            issuer: "https://identity.example".into(),
            authorization_endpoint: Url::parse("https://identity.example/authorize").unwrap(),
            token_endpoint: srv.url.join("token").unwrap(),
            jwks_uri: srv.url.join("keys").unwrap()
        })
        .is_ok());
    let (_, reply, _) = call(
        &a,
        M::GET,
        "/api/auth/nyxid/login?lang=zh",
        HeaderMap::new(),
        Value::Null,
    )
    .await;
    let url = Url::parse(reply["location"].to_str().unwrap()).unwrap();
    let q: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(q["code_challenge_method"], "S256");
    *params.lock().unwrap() = q.clone();
    let mut h = HeaderMap::new();
    let flow = reply["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    h.insert("cookie", flow.parse().unwrap());
    let path = format!("/api/auth/nyxid/callback?code=fixture&state={}", q["state"]);
    let (_, reply, _) = call(&a, M::GET, &path, h, Value::Null).await;
    assert_eq!(reply["location"], "/zh/#account");
    let session = reply
        .get_all(SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap())
        .find(|s| s.starts_with("__Host-chrono-session="))
        .unwrap();
    assert!(session.contains("HttpOnly") && session.contains("Secure"));
    let mut h = HeaderMap::new();
    h.insert(
        "cookie",
        session.split(';').next().unwrap().parse().unwrap(),
    );
    h.insert("origin", ORIGIN.parse().unwrap());
    let (_, verified) = verified_browser_session(&a, &h).unwrap();
    assert_eq!(verified.issuer, "https://identity.example");
    assert_eq!(verified.subject, "alice");
    let db = a.store.grants().await.unwrap();
    let rec = db
        .find_one(doc! {"subject":"alice"})
        .await
        .unwrap()
        .unwrap();
    assert!(!rec.to_string().contains("test-access"));
    assert_eq!(
        expect(
            &a,
            M::GET,
            "/api/v1/discussions/context",
            &h,
            Value::Null,
            200
        )
        .await["organizations"][0]["role"],
        "admin"
    );
    let row = expect(
        &a,
        M::POST,
        "/api/v1/threads",
        &h,
        json!({"title":"org","body":"internal","ownerType":"organization","orgId":"org"}),
        201,
    )
    .await;
    let path = format!("/api/v1/threads/{}", row["thread"]["id"].as_str().unwrap());
    *role.lock().unwrap() = "viewer".into();
    let p = expect(&a, M::GET, &path, &h, Value::Null, 200).await;
    assert_eq!(p["thread"]["permissions"]["comment"], false);
    *role.lock().unwrap() = "revoked".into();
    expect(&a, M::GET, &path, &h, Value::Null, 404).await;
    expect(&a, M::POST, "/api/auth/nyxid/logout", &h, Value::Null, 200).await;
    assert!(db
        .find_one(doc! {"subject":"alice"})
        .await
        .unwrap()
        .is_none());
    a.store.db.drop().await.unwrap();
}

#[tokio::test]
#[ignore = "requires TEST_MONGODB_URI"]
async fn discussions_persist_and_guard_visibility_and_pagination() {
    let a = mongo_app().await;
    let alice = browser(&a, "alice", None);
    let bob = browser(&a, "bob", None);
    let guest = HeaderMap::new();
    let row = expect(
        &a,
        M::POST,
        "/api/v1/threads",
        &alice,
        json!({"title":"hello","body":"first","ownerType":"personal"}),
        201,
    )
    .await;
    let thread = &row["thread"];
    assert!(thread["createdAt"].as_str().is_some());
    let path = format!("/api/v1/threads/{}", thread["id"].as_str().unwrap());
    let replies = format!("{path}/comments");
    expect(&a, M::GET, &path, &bob, Value::Null, 404).await;
    let edit = json!({"visibility":"public","expectedVisibility":"private"});
    let reply = json!({"body":"private reply","expectedVisibility":"private"});
    let (publish, post) = tokio::join!(
        call(&a, M::PATCH, &path, alice.clone(), edit.clone()),
        call(&a, M::POST, &replies, alice.clone(), reply)
    );
    assert!(matches!(
        (publish.0.as_u16(), post.0.as_u16()),
        (200, 409) | (409, 201)
    ));
    if post.0 == StatusCode::CREATED {
        let id = post.2["comment"]["id"].as_str().unwrap();
        expect(
            &a,
            M::DELETE,
            &format!("{replies}/{id}"),
            &alice,
            Value::Null,
            204,
        )
        .await;
        expect(&a, M::PATCH, &path, &alice, edit, 200).await;
    }
    expect(
        &a,
        M::PATCH,
        &path,
        &alice,
        json!({"body":"private edit","expectedVisibility":"private"}),
        409,
    )
    .await;
    expect(
        &a,
        M::POST,
        &replies,
        &alice,
        json!({"body":"stale","expectedVisibility":"private"}),
        409,
    )
    .await;
    let mut ids = std::collections::HashSet::new();
    for i in 0..22 {
        let response = expect(
            &a,
            M::POST,
            &replies,
            &bob,
            json!({"body":i.to_string(),"expectedVisibility":"public"}),
            201,
        )
        .await;
        ids.insert(response["comment"]["id"].as_str().unwrap().to_owned());
    }
    let items = expect(&a, M::GET, &replies, &guest, Value::Null, 200).await;
    let first = items["comments"].as_array().unwrap();
    assert_eq!(first.len(), 20);
    let next = expect(
        &a,
        M::GET,
        &format!("{replies}?before={}", items["nextCursor"].as_str().unwrap()),
        &guest,
        Value::Null,
        200,
    )
    .await;
    for r in first.iter().chain(next["comments"].as_array().unwrap()) {
        assert!(ids.remove(r["id"].as_str().unwrap()));
    }
    assert!(ids.is_empty());
    assert!(next["nextCursor"].is_null());
    let comment = format!("{replies}/{}", first[0]["id"].as_str().unwrap());
    expect(
        &a,
        M::PATCH,
        &comment,
        &alice,
        json!({"body":"other","expectedVisibility":"public"}),
        403,
    )
    .await;
    expect(
        &a,
        M::PATCH,
        &comment,
        &bob,
        json!({"body":"updated","expectedVisibility":"public"}),
        200,
    )
    .await;
    expect(&a, M::DELETE, &comment, &alice, Value::Null, 204).await;
    let mut e = settings();
    e.insert("MONGODB_DATABASE".into(), a.store.db.name().into());
    e.insert(
        "MONGODB_URI".into(),
        std::env::var("TEST_MONGODB_URI").unwrap(),
    );
    let restarted = Application::new(defaults(), &e).await.unwrap();
    assert_eq!(
        expect(&restarted, M::GET, &path, &guest, Value::Null, 200).await["thread"]["commentCount"],
        21
    );
    let feed = expect(
        &restarted,
        M::GET,
        "/api/v1/threads?space=public",
        &guest,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(feed["threads"][0]["id"], thread["id"]);
    assert!(feed["threads"][0].get("body").is_none());
    expect(&a, M::DELETE, &path, &alice, Value::Null, 204).await;
    expect(&a, M::GET, &path, &guest, Value::Null, 404).await;
    a.store.db.drop().await.unwrap();
}
