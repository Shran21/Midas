use axum::{
    body::{Body, to_bytes},
    http::{Request, Response, StatusCode},
};
use midas_server::panel::Panel;
use tower::ServiceExt;

struct Folder(std::path::PathBuf);

impl Folder {
    fn new(files: &[(&str, &str)]) -> Self {
        let root = std::env::temp_dir().join(format!("midas-panel-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("assets")).unwrap();
        for (name, text) in files {
            std::fs::write(root.join(name), text).unwrap();
        }
        Self(root)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn ask(router: &axum::Router, path: &str, headers: &[(&str, &str)]) -> Response<Body> {
    let mut request = Request::get(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn text(response: Response<Body>) -> String {
    String::from_utf8(
        to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap()
}

#[tokio::test]
async fn the_panel_is_served_beside_the_api() {
    let folder = Folder::new(&[
        ("index.html", "<p>panel</p>"),
        ("sw.js", "worker"),
        ("assets/index-abc.js", "script"),
        ("assets/index-abc.js.gz", "packed"),
    ]);
    let router = midas_server::web_router().merge(Panel::open(&folder.0).unwrap().router());

    let page = ask(&router, "/", &[]).await;
    assert_eq!(page.status(), StatusCode::OK);
    let headers = page.headers().clone();
    assert_eq!(headers["content-type"], "text/html; charset=utf-8");
    assert_eq!(headers["cache-control"], "no-cache");
    let policy = headers["content-security-policy"].to_str().unwrap();
    assert!(policy.starts_with("default-src 'none'; script-src 'self';"));
    assert!(policy.contains("frame-ancestors 'none'"));
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(text(page).await, "<p>panel</p>");

    let tag = headers["etag"].to_str().unwrap();
    let same = ask(&router, "/", &[("if-none-match", tag)]).await;
    assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(text(same).await, "");

    let script = ask(&router, "/assets/index-abc.js", &[]).await;
    assert!(
        script.headers()["cache-control"]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    assert!(!script.headers().contains_key("content-encoding"));
    assert_eq!(text(script).await, "script");
    let packed = ask(
        &router,
        "/assets/index-abc.js",
        &[("accept-encoding", "br, gzip;q=0.8")],
    )
    .await;
    assert_eq!(packed.headers()["content-encoding"], "gzip");
    assert_eq!(text(packed).await, "packed");
    let refused = ask(
        &router,
        "/assets/index-abc.js",
        &[("accept-encoding", "gzip;q=0")],
    )
    .await;
    assert_eq!(text(refused).await, "script");

    for path in [
        "/missing",
        "/assets",
        "/assets/../index.html",
        "/assets/index-abc.js.gz",
        "/%2e%2e/index.html",
    ] {
        let response = ask(&router, path, &[]).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let health = ask(&router, "/health/live", &[]).await;
    assert_eq!(text(health).await, r#"{"status":"ok"}"#);
}

#[test]
fn a_directory_that_is_not_a_panel_is_refused() {
    let without_page = Folder::new(&[("sw.js", "worker")]);
    assert!(Panel::open(&without_page.0).is_err());
    let with_secret = Folder::new(&[("index.html", ""), ("server.key", "secret")]);
    assert!(Panel::open(&with_secret.0).is_err());
    assert!(Panel::open(&with_secret.0.join("missing")).is_err());
}
