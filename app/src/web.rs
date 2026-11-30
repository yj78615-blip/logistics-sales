use crate::db::{self, Category, ChecklistItem, NewProduct, Product, Status};
use crate::llm::Llm;
use crate::pipeline::{check_product, Llms};
use crate::required::RequiredItems;
use crate::search::{get_source, grade_label};
use axum::extract::{Form, Path, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::Router;
use maud::{html, Markup, DOCTYPE};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Arc;

const BANNER: &str = "이 결과는 확인을 돕는 자료입니다. 최종 판단은 관세사·세무사에게 확인하세요.";
const CSS: &str = "body{font-family:sans-serif;max-width:860px;margin:2em auto;padding:0 1em}.banner{background:#fff3cd;padding:.6em 1em;border-radius:6px}.err{background:#f8d7da;padding:.6em 1em;border-radius:6px}.item{border:1px solid #ddd;border-radius:6px;padding:.6em 1em;margin:.6em 0}.badge{font-size:.8em;padding:.1em .5em;border-radius:4px;background:#eee}.warn{color:#b35900}blockquote{margin:.4em 0;color:#555}label{display:block;margin:.5em 0}";

#[derive(Clone)]
pub struct AppState {
    pub db_path: PathBuf,
    pub local: Arc<dyn Llm + Send + Sync>,
    pub claude: Arc<dyn Llm + Send + Sync>,
    pub req: Arc<RequiredItems>,
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/products/new", get(new_form))
        .route("/products", post(create))
        .route("/products/{id}", get(show))
        .route("/products/{id}/recheck", post(recheck))
        .layer(axum::middleware::from_fn(local_only))
        .with_state(state)
}

const ALLOWED_HOSTS: [&str; 2] = ["127.0.0.1:8787", "localhost:8787"];

/// DNS 리바인딩·CSRF 방어: Host는 로컬 주소만, POST의 Origin은 (있으면) 로컬 주소만.
async fn local_only(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let allowed = {
        let h = |n: axum::http::HeaderName| req.headers().get(n).and_then(|v| v.to_str().ok());
        let host_ok = h(axum::http::header::HOST).is_some_and(|v| ALLOWED_HOSTS.contains(&v));
        let origin_ok = req.method() != axum::http::Method::POST
            || h(axum::http::header::ORIGIN).is_none_or(|o| o.strip_prefix("http://").is_some_and(|o| ALLOWED_HOSTS.contains(&o)));
        host_ok && origin_ok
    };
    if !allowed {
        return (axum::http::StatusCode::FORBIDDEN, "허용되지 않은 요청").into_response();
    }
    next.run(req).await
}

struct AppErr(anyhow::Error);
impl<E: Into<anyhow::Error>> From<E> for AppErr {
    fn from(e: E) -> Self {
        Self(e.into())
    }
}
impl IntoResponse for AppErr {
    fn into_response(self) -> Response {
        (axum::http::StatusCode::INTERNAL_SERVER_ERROR, format!("내부 오류: {}", self.0)).into_response()
    }
}
type Res = Result<Response, AppErr>;

fn page(title: &str, body: Markup) -> Html<String> {
    Html(
        html! {
            (DOCTYPE)
            html lang="ko" {
                head {
                    meta charset="utf-8";
                    title { (title) }
                    style { (maud::PreEscaped(CSS)) }
                }
                body {
                    p.banner { (BANNER) }
                    p { a href="/" { "제품 목록" } " | " a href="/products/new" { "새 제품" } }
                    (body)
                }
            }
        }
        .into_string(),
    )
}

async fn index(State(s): State<AppState>) -> Res {
    let conn = db::open(&s.db_path)?;
    let mut rows = vec![];
    for p in db::list_products(&conn)? {
        let items = db::load_checklist(&conn, p.id)?;
        let n = |st: Status| items.iter().filter(|i| i.status == st).count();
        let created: String = conn.query_row("SELECT created_at FROM products WHERE id=?", [p.id], |r| r.get(0))?;
        rows.push((p, created, n(Status::Verified), n(Status::NeedsCheck), n(Status::PossiblyMissing)));
    }
    Ok(page("제품 목록", html! {
        h1 { "제품 목록" }
        p { a href="/products/new" { "새 제품" } }
        table {
            tr { th { "제품명" } th { "등록일" } th { "확인됨" } th { "확인 필요" } th { "누락 가능" } }
            @for (p, created, a, b, c) in &rows {
                tr { td { a href={"/products/" (p.id)} { (p.name) } } td { (created) } td { (a) } td { (b) } td { (c) } }
            }
        }
    }).into_response())
}

fn form_markup(error: Option<&str>) -> Html<String> {
    page("새 제품", html! {
        h1 { "새 제품" }
        @if let Some(e) = error { p.err { (e) } }
        form method="post" action="/products" {
            label { "제품명 (필수) " input name="name" required; }
            label { "설명 (필수) " textarea name="description" required {} }
            label { "재질 " input name="material"; }
            label { input type="checkbox" name="powered"; " 전원 사용" }
            label { input type="checkbox" name="wireless"; " 무선 기능" }
            label { "대상 연령 " input name="target_age"; }
            button { "등록하고 확인" }
        }
    })
}

async fn new_form() -> Html<String> {
    form_markup(None)
}

#[derive(Deserialize)]
struct ProductForm {
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    material: String,
    powered: Option<String>,
    wireless: Option<String>,
    #[serde(default)]
    target_age: String,
}

/// 확인을 실행해 결과 또는 오류를 DB에 저장한다 (블로킹 작업).
fn run_check(s: &AppState, id: i64) -> anyhow::Result<()> {
    let conn = db::open(&s.db_path)?;
    let Some(p) = db::get_product(&conn, id)? else { return Ok(()) };
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let llms = Llms { local: s.local.as_ref(), claude: s.claude.as_ref() };
    match check_product(&conn, &llms, &s.req, &p, &today) {
        Ok((cl, items)) => {
            db::set_classification(&conn, id, &cl.types, &cl.hs_candidates)?;
            db::save_checklist(&conn, id, &items)?;
            db::set_error(&conn, id, None)?;
        }
        Err(e) => db::set_error(&conn, id, Some(&format!("{e:#}")))?,
    }
    Ok(())
}

async fn check(s: &AppState, id: i64) -> Res {
    let s2 = s.clone();
    tokio::task::spawn_blocking(move || run_check(&s2, id)).await??;
    Ok(Redirect::to(&format!("/products/{id}")).into_response())
}

async fn create(State(s): State<AppState>, Form(f): Form<ProductForm>) -> Res {
    let (name, description) = (f.name.trim(), f.description.trim());
    if name.is_empty() || description.is_empty() {
        return Ok(form_markup(Some("제품명과 설명을 입력하세요.")).into_response());
    }
    let age = f.target_age.trim();
    let id = db::insert_product(
        &db::open(&s.db_path)?,
        &NewProduct {
            name: name.into(),
            description: description.into(),
            material: f.material.trim().into(),
            powered: f.powered.is_some(),
            wireless: f.wireless.is_some(),
            target_age: (!age.is_empty()).then(|| age.to_string()),
        },
    )?;
    check(&s, id).await
}

async fn recheck(State(s): State<AppState>, Path(id): Path<i64>) -> Res {
    check(&s, id).await
}

fn item_markup(conn: &rusqlite::Connection, i: &ChecklistItem) -> anyhow::Result<Markup> {
    let src = match &i.source_id {
        Some(id) => get_source(conn, id)?,
        None => None,
    };
    Ok(html! {
        div.item {
            span.badge { (i.status.as_str()) } " " strong { (i.action) }
            p { (i.explanation) }
            @if let Some(s) = &src {
                p {
                    "근거: " (grade_label(s)) " — " (s.title) " " (s.article) " "
                    @if s.url.starts_with("http") { a href=(s.url) { "원문 링크" } }
                }
                @if let Some(q) = &i.quote { blockquote { (q) } }
            }
            @if let Some(u) = &i.upcoming_change { p.warn { "시행 예정 개정: " (u) } }
            @if matches!(i.status, Status::NeedsCheck | Status::PossiblyMissing) && !i.status_reason.is_empty() {
                p { "사유: " (i.status_reason) }
            }
        }
    })
}

async fn show(State(s): State<AppState>, Path(id): Path<i64>) -> Res {
    let conn = db::open(&s.db_path)?;
    let Some(p): Option<Product> = db::get_product(&conn, id)? else {
        return Ok((axum::http::StatusCode::NOT_FOUND, "제품을 찾을 수 없습니다").into_response());
    };
    let items = db::load_checklist(&conn, id)?;
    let mut groups = vec![];
    for cat in [Category::Legal, Category::Tax, Category::Logistics] {
        let mut v = vec![];
        for i in items.iter().filter(|i| i.category == cat) {
            v.push(item_markup(&conn, i)?);
        }
        groups.push((cat.as_str(), v));
    }
    Ok(page(&p.name, html! {
        h1 { (p.name) }
        p { (p.description) }
        @if let Some(e) = &p.last_error {
            div.err {
                p { "오류: " (e) }
                form method="post" action={"/products/" (p.id) "/recheck"} { button { "다시 실행" } }
            }
        }
        @if !p.types.is_empty() || !p.hs.is_empty() {
            h2 { "분류 결과" }
            p { "제품 유형: " (p.types.join(", ")) " (확정은 관세사가 합니다)" }
            p { "HS 후보: " (p.hs.join(", ")) " (확정은 관세사가 합니다)" }
        }
        @for (label, v) in &groups {
            @if !v.is_empty() {
                h2 { (label) }
                @for m in v { (m) }
            }
        }
    }).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::FakeLlm;
    use anyhow::anyhow;
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use http_body_util::BodyExt;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    static N: AtomicUsize = AtomicUsize::new(0);

    fn test_state(local: FakeLlm, claude: FakeLlm) -> AppState {
        let p = std::env::temp_dir().join(format!("ls-web-{}-{}.db", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_file(&p);
        AppState { db_path: p, local: Arc::new(local), claude: Arc::new(claude), req: Arc::new(crate::required::RequiredItems { items: vec![] }) }
    }
    fn post_form(uri: &str, body: &str) -> Request<Body> {
        Request::post(uri).header(header::HOST, "127.0.0.1:8787").header(header::CONTENT_TYPE, "application/x-www-form-urlencoded").body(Body::from(body.to_string())).unwrap()
    }
    async fn get_body(app: axum::Router, uri: &str) -> String {
        let res = app.oneshot(Request::get(uri).header(header::HOST, "localhost:8787").body(Body::empty()).unwrap()).await.unwrap();
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
    }

    #[tokio::test]
    async fn failed_check_keeps_product_and_shows_error() {
        let state = test_state(FakeLlm::new(vec![Err(anyhow!("API 키 없음"))]), FakeLlm::new(vec![]));
        let res = router(state.clone()).oneshot(post_form("/products", "name=가습기&description=책상용")).await.unwrap();
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        let page = get_body(router(state), "/products/1").await;
        assert!(page.contains("API 키 없음") && page.contains("다시 실행") && page.contains("관세사·세무사"));
    }
    #[tokio::test]
    async fn empty_name_rejected() {
        let res = router(test_state(FakeLlm::new(vec![]), FakeLlm::new(vec![]))).oneshot(post_form("/products", "name=+&description=x")).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
        assert!(body.contains("제품명과 설명을 입력하세요"));
    }
    #[tokio::test]
    async fn bad_host_and_foreign_origin_rejected() {
        let app = || router(test_state(FakeLlm::new(vec![Err(anyhow!("x"))]), FakeLlm::new(vec![])));
        let evil_host = Request::get("/").header(header::HOST, "evil.com").body(Body::empty()).unwrap();
        assert_eq!(app().oneshot(evil_host).await.unwrap().status(), StatusCode::FORBIDDEN);
        let no_host = Request::get("/").body(Body::empty()).unwrap();
        assert_eq!(app().oneshot(no_host).await.unwrap().status(), StatusCode::FORBIDDEN);
        let mut evil = post_form("/products", "name=a&description=b");
        evil.headers_mut().insert(header::ORIGIN, "http://evil.com".parse().unwrap());
        assert_eq!(app().oneshot(evil).await.unwrap().status(), StatusCode::FORBIDDEN);
        let mut good = post_form("/products", "name=a&description=b");
        good.headers_mut().insert(header::ORIGIN, "http://localhost:8787".parse().unwrap());
        assert_eq!(app().oneshot(good).await.unwrap().status(), StatusCode::SEE_OTHER);
        assert_eq!(app().oneshot(post_form("/products", "name=a&description=b")).await.unwrap().status(), StatusCode::SEE_OTHER);
    }
    #[tokio::test]
    async fn html_is_escaped() {
        let state = test_state(FakeLlm::new(vec![Err(anyhow!("x"))]), FakeLlm::new(vec![]));
        router(state.clone()).oneshot(post_form("/products", "name=%3Cscript%3E&description=d")).await.unwrap();
        let list = get_body(router(state), "/").await;
        assert!(list.contains("&lt;script&gt;") && !list.contains("<script>"));
    }
}
