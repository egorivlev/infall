//! How long everyone else waits while PDFs are searched, stored and read
//! (docs/specs/scale.md): a Local Workspace with a library of PDFs and their text, and small
//! requests sent one after the other all the while.

use std::path::Path;
use std::time::{Duration, Instant};

use reqwest::{Method, header};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{Gen, Size, ms};
use crate::local::{LocalOptions, Preset, start_local};
use crate::store::{SqliteStore, Store};

/// A library of PDFs, and the one large PDF stored and read while the others wait.
#[derive(Debug, Clone)]
pub struct Library {
    pub files: usize,
    pub pages: usize,
    /// The size of each file; its text comes besides.
    pub file_bytes: usize,
    pub large_bytes: usize,
}

/// The waits of one small request, sent again and again.
#[derive(Debug, Clone, Copy, Default)]
pub struct Waits {
    pub requests: usize,
    pub median_ms: f64,
    pub max_ms: f64,
}

/// What small requests waited while something else went on. It is done once for each kind;
/// `took_ms` is how long it took then.
#[derive(Debug, Clone, Copy, Default)]
pub struct Meanwhile {
    pub took_ms: [f64; 3],
    /// `GET /api/me`: the session alone.
    pub me: Waits,
    /// What a window reads from the database when it opens, in turn: Members, To-dos,
    /// Suggestions, Comments and For you.
    pub lists: Waits,
    pub edit: Waits,
}

#[derive(Debug, Clone, Default)]
pub struct LibraryMeasured {
    /// Characters of text in the library.
    pub text_chars: usize,
    pub nothing: Meanwhile,
    /// One search that reads every page.
    pub search: Meanwhile,
    /// The same for words that are common.
    pub common: Meanwhile,
    /// Several searches.
    pub searches: Meanwhile,
    /// `PUT /api/files/pdf` of the large file.
    pub store: Meanwhile,
    /// `GET /api/files/pdf/{hash}` of it.
    pub read: Meanwhile,
}

#[derive(Clone)]
struct Client {
    http: reqwest::Client,
    origin: String,
    cookie: String,
}

impl Client {
    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<reqwest::Body>,
    ) -> Result<Vec<u8>, String> {
        let mut req = self
            .http
            .request(method.clone(), format!("{}{path}", self.origin))
            .header(header::COOKIE, &self.cookie)
            .header(header::ORIGIN, &self.origin)
            .header("x-infall-request", "1");
        if let Some(body) = body {
            req = req
                .header(header::CONTENT_TYPE, "application/json")
                .body(body);
        }
        let res = req.send().await.map_err(|e| e.to_string())?;
        let status = res.status();
        let body = res.bytes().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!(
                "{method} {path}: {status} {}",
                String::from_utf8_lossy(&body)
            ));
        }
        Ok(body.to_vec())
    }

    /// Sends the small requests in turn until `busy` is over.
    async fn waits<T>(
        &self,
        small: &[(Method, String, Option<String>)],
        busy: impl Future<Output = Result<T, String>>,
    ) -> Result<(f64, Waits), String> {
        let mut small = small.iter().cycle();
        let mut times = Vec::new();
        let started = Instant::now();
        let mut took = None;
        tokio::pin!(busy);
        while took.is_none() {
            let Some((method, path, body)) = small.next() else {
                return Err("no small request".to_string());
            };
            let sent = Instant::now();
            let answer = self.send(method.clone(), path, body.clone().map(Into::into));
            tokio::pin!(answer);
            loop {
                tokio::select! {
                    done = &mut busy, if took.is_none() => { done?; took = Some(ms(started)); }
                    answered = &mut answer => { answered?; break; }
                }
            }
            times.push(ms(sent));
        }
        times.sort_by(f64::total_cmp);
        let waits = Waits {
            requests: times.len(),
            median_ms: times[times.len() / 2],
            max_ms: times[times.len() - 1],
        };
        Ok((took.unwrap_or_default(), waits))
    }
}

/// `n` bytes that start as a PDF and are different for every `which`.
fn pdf(n: usize, which: usize) -> Vec<u8> {
    let mut bytes = format!("%PDF-1.7\n{which}\n").into_bytes();
    let mut x = which as u32 | 1;
    while bytes.len() < n {
        // xorshift: like a compressed file, nothing that packs or repeats.
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        bytes.extend_from_slice(&x.to_le_bytes());
    }
    bytes.truncate(n);
    bytes
}

fn hash_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Puts `library` into the database at `db`; returns how many characters its text has.
fn fill(library: &Library, db: &Path, scratch: &Path) -> Result<usize, String> {
    let store = SqliteStore::open(db).map_err(|e| e.to_string())?;
    let size = Size::small();
    let mut words = Gen::new(&size);
    let from = scratch.join("library.pdf");
    let mut chars = 0;
    for i in 0..library.files {
        let bytes = pdf(library.file_bytes, i);
        std::fs::write(&from, &bytes).map_err(|e| e.to_string())?;
        let hash = hash_of(&bytes);
        store
            .insert_pdf(&hash, bytes.len() as u64, &from, 0)
            .map_err(|e| e.to_string())?;
        // Pages of about 3 000 characters in lines of about 80, as a PDF's text comes.
        let pages: Vec<String> = (0..library.pages)
            .map(|_| {
                let mut page = String::new();
                let mut line = 0;
                while page.len() < 3000 {
                    for word in words.rng.paragraph(5).split_whitespace() {
                        page.push_str(word);
                        line += word.len() + 1;
                        page.push(if line > 80 { '\n' } else { ' ' });
                        line = if line > 80 { 0 } else { line };
                    }
                }
                page
            })
            .collect();
        chars += pages.iter().map(|p| p.chars().count()).sum::<usize>();
        store
            .set_pdf_text(&hash, &pages)
            .map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(&from);
    Ok(chars)
}

/// Makes a Local Workspace with `library` in `scratch`, which must exist and not hold one
/// yet, serves it, and measures the waits.
pub async fn measure_library(
    library: &Library,
    web_dir: &Path,
    scratch: &Path,
) -> Result<LibraryMeasured, String> {
    let db = scratch.join("library.db");
    let options = LocalOptions {
        db: db.clone(),
        web_dir: web_dir.to_path_buf(),
        preset: Preset::Blank,
        member_name: "Scale Test".to_string(),
        port: None,
        read_only: false,
        moved_to: None,
    };
    let server = start_local(options).await.map_err(|e| e.to_string())?;
    let text_chars = {
        let (library, db, scratch) = (library.clone(), db.clone(), scratch.to_path_buf());
        tokio::task::spawn_blocking(move || fill(&library, &db, &scratch))
            .await
            .map_err(|e| e.to_string())??
    };
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;
    let entered = http.get(server.entry_url()).send().await;
    let cookie = entered
        .map_err(|e| e.to_string())?
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .ok_or("the entry gave no cookie")?
        .to_string();
    let client = Client {
        http,
        origin: server.origin().to_string(),
        cookie,
    };
    let branches = client.send(Method::GET, "/api/branches", None).await?;
    let branches: Value = serde_json::from_slice(&branches).map_err(|e| e.to_string())?;
    let main = branches["branches"][0]["id"].as_str().ok_or("no main")?;
    let ops = format!("/api/branches/{main}/ops");
    let card = uuid::Uuid::new_v4();
    let create = json!({ "ops": [{ "Create": { "entity": card, "kind": "Card", "fields": {} } }] });
    client
        .send(Method::POST, &ops, Some(create.to_string().into()))
        .await?;
    let edit = json!({ "ops": [
        { "Set": { "entity": card, "field": "x", "value": { "Float": 1.0 } } }
    ] });
    let lists = [
        "/api/members",
        "/api/todos",
        &format!("/api/suggestions?branch={main}"),
        "/api/comments/counts",
        "/api/for-you",
    ];
    let small = [
        vec![(Method::GET, "/api/me".to_string(), None)],
        lists
            .iter()
            .map(|path| (Method::GET, path.to_string(), None))
            .collect(),
        vec![(Method::POST, ops, Some(edit.to_string()))],
    ];

    let search_for = async |words: &str| {
        let path = format!("/api/search/pdf?q={words}");
        client.send(Method::GET, &path, None).await
    };
    let search = async || search_for("the%20unheard%20of%20quagga").await;
    let mut out = LibraryMeasured {
        text_chars,
        ..LibraryMeasured::default()
    };
    search().await?;
    for (i, small) in small.iter().enumerate() {
        let note = |to: &mut Meanwhile, (took, waits): (f64, Waits)| {
            to.took_ms[i] = took;
            *[&mut to.me, &mut to.lists, &mut to.edit][i] = waits;
        };
        let idle = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            Ok(())
        };
        note(&mut out.nothing, client.waits(small, idle).await?);
        note(&mut out.search, client.waits(small, search()).await?);
        let common = search_for("the%20the%20the%20of");
        note(&mut out.common, client.waits(small, common).await?);
        let on_and_on = async || {
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until {
                search().await?;
            }
            Ok::<_, String>(())
        };
        let several = futures_util::future::try_join_all((0..8).map(|_| on_and_on()));
        note(&mut out.searches, client.waits(small, several).await?);
        let large = pdf(library.large_bytes, library.files + i);
        let path = format!("/api/files/pdf/{}", hash_of(&large));
        let store = client.send(Method::PUT, "/api/files/pdf", Some(large.into()));
        note(&mut out.store, client.waits(small, store).await?);
        let read = client.send(Method::GET, &path, None);
        note(&mut out.read, client.waits(small, read).await?);
    }
    server.stop().await;
    Ok(out)
}
