mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::*;
use serde_json::json;

#[tokio::test]
async fn unknown_api_routes_are_json_404_never_the_ui() {
    let app = TestApp::new();
    for path in ["/api/nope", "/api/", "/api", "/api/branches/x/nope"] {
        let res = app.get(path, None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(res.code(), "not_found", "{path}");
        assert!(!res.text.contains("Infall UI"), "{path}");
    }
    // A wrong method on a known API route is also JSON.
    let res = app.get("/api/auth/login", None).await;
    assert_eq!(res.code(), "not_found");
}

#[tokio::test]
async fn ui_paths_serve_index_html_and_files_serve_themselves() {
    let app = TestApp::new();
    for path in ["/", "/some/ui/path", "/invite/abc"] {
        let res = app.get(path, None).await;
        assert_eq!(res.status, StatusCode::OK, "{path}");
        assert!(res.text.contains("Infall UI"), "{path}");
        assert!(
            res.headers["content-type"]
                .to_str()
                .unwrap()
                .starts_with("text/html")
        );
    }
    let js = app.get("/assets/app.js", None).await;
    assert_eq!(js.status, StatusCode::OK);
    assert!(js.text.contains("console.log"));
    // The UI's entry page is asked for again every time, so an updated server shows its new UI;
    // the files it names carry their content in their name and may be kept.
    let index = app.get("/", None).await;
    assert_eq!(index.headers["cache-control"], "no-cache");
    assert_eq!(
        js.headers["cache-control"],
        "public, max-age=31536000, immutable"
    );
    // A missing asset falls back to the entry page: never kept.
    let missing = app.get("/assets/gone.js", None).await;
    assert_eq!(missing.headers["cache-control"], "no-cache");
}

#[tokio::test]
async fn an_answer_of_the_api_is_never_kept_unless_it_says_so() {
    let app = TestApp::new();
    let admin = app.admin().await;
    let main = app.main_branch(&admin).await;
    let ops = format!("/api/branches/{main}/ops");
    let edit = json!({ "ops": [create_card(&new_id(), "A")] });
    let mut answers = vec![app.post(&ops, Some(&admin), edit).await];
    for path in [
        "/api/health",
        "/api/me",
        "/api/branches",
        &format!("/api/branches/{main}/board"),
        &format!("/api/branches/{main}/changes"),
    ] {
        answers.push(app.get(path, Some(&admin)).await);
    }
    assert!(answers.iter().all(|res| res.status == StatusCode::OK));
    // Refusals too, wherever they are made: no session, no `Origin`, no such route.
    answers.push(app.get("/api/me", None).await);
    let bare = Request::post(ops).body(Body::empty()).unwrap();
    answers.push(app.send(bare).await);
    answers.push(app.get("/api/nope", None).await);
    answers.push(app.get("/api", None).await);
    for res in answers {
        let kept: Vec<_> = res.headers.get_all("cache-control").iter().collect();
        assert_eq!(kept, ["no-store"], "{} {}", res.status, res.text);
    }
}

#[tokio::test]
async fn path_traversal_does_not_escape_the_web_dir() {
    let app = TestApp::new();
    // A secret right next to the web dir.
    let secret = app.web.path().parent().unwrap().join("infall-secret.txt");
    std::fs::write(&secret, "TOP SECRET RESEARCH").unwrap();
    let name = secret.file_name().unwrap().to_str().unwrap();
    for path in [
        format!("/../{name}"),
        format!("/assets/../../{name}"),
        format!("/%2e%2e/{name}"),
        format!("/..%2f{name}"),
        format!("/assets/%2e%2e/%2e%2e/{name}"),
        format!("/..%5c{name}"),
    ] {
        let req = Request::builder().uri(path.as_str()).body(Body::empty());
        let Ok(req) = req else { continue };
        let res = app.send(req).await;
        assert!(!res.text.contains("TOP SECRET"), "{path} leaked");
    }
    std::fs::remove_file(secret).unwrap();
}
