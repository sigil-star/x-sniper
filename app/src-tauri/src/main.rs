// x sniper, desktop version.
//
// The window is a small web page (../ui). That page runs the checking loop;
// this file only does what a web page can't: talk to x.com without CORS
// getting in the way, and read/write a few files in the app's data folder.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::Manager;

// What x.com's own "change username" page sends: the web app's public token
// (every visitor's browser has the same one, so it isn't a secret; your login
// is the cookies) and the ID of the username query. Both live in x.com's
// JavaScript and can change when X ships a new build. These are the values at
// release time; when they stop working, the app reads the current ones from
// x.com (see `discover`) and keeps them in x.json.
const DEFAULT_BEARER: &str = "AAAAAAAAAAAAAAAAAAAAANRILgAAAAAAnNwIzUejRCOuH5E6I8xnZz4puTs%3D1Zv7ttfk8LF81IUq16cHjhLTvJu4FA33AGWWjCpTnA";
const DEFAULT_QUERY_ID: &str = "1bMz-9lPrmIXrhFmXntTHw";
const OPERATION: &str = "GetUsernameAvailabilityAndSuggestions";

// Don't re-read x.com's scripts more often than this, even if checks keep failing.
const REDISCOVER_AFTER: Duration = Duration::from_secs(10 * 60);
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:150.0) Gecko/20100101 Firefox/150.0";

// The only files the UI may read or write, all inside the app's data folder.
const FILES: [&str; 3] = ["hits.txt", "checked.txt", "session.json"];

// Links shown in the credits popup. Fixed here so the page can't open anything else.
const CREDIT_URLS: [&str; 2] = ["https://vain.bio/1", "https://x.com/s_xists"];

struct Http(reqwest::Client);

// ---------------------------------------------------------------- x.com's current build

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct WebApp {
    bearer: String,
    query_id: String,
}

impl Default for WebApp {
    fn default() -> Self {
        WebApp { bearer: DEFAULT_BEARER.into(), query_id: DEFAULT_QUERY_ID.into() }
    }
}

/// The values in use right now, plus when we last looked them up.
struct Live {
    web: Mutex<WebApp>,
    looked_up: Mutex<Option<Instant>>,
    cache: Option<PathBuf>, // x.json in the data folder
}

impl Live {
    fn load(cache: Option<PathBuf>) -> Live {
        let saved = cache
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<WebApp>(&s).ok())
            .filter(|w| looks_valid(w));
        Live { web: Mutex::new(saved.unwrap_or_default()), looked_up: Mutex::new(None), cache }
    }

    fn current(&self) -> WebApp {
        self.web.lock().unwrap().clone()
    }

    /// Reads the current values from x.com, at most once per REDISCOVER_AFTER.
    /// Returns them only if they differ from what we were using, i.e. when a
    /// retry is worth it.
    async fn refresh(&self, client: &reqwest::Client, cookie: &str) -> Option<WebApp> {
        {
            let mut last = self.looked_up.lock().unwrap();
            if last.is_some_and(|t| t.elapsed() < REDISCOVER_AFTER) {
                return None;
            }
            *last = Some(Instant::now());
        }
        let found = discover(client, cookie).await.ok()?;
        let mut web = self.web.lock().unwrap();
        if *web == found {
            return None;
        }
        *web = found.clone();
        if let Some(p) = &self.cache {
            if let Some(dir) = p.parent() {
                let _ = fs::create_dir_all(dir);
            }
            let _ = fs::write(p, serde_json::to_string_pretty(&found).unwrap_or_default());
        }
        Some(found)
    }
}

fn looks_valid(w: &WebApp) -> bool {
    w.bearer.starts_with("AAAAAAAAAAAAAAAAAAAAA") && w.bearer.len() > 60 && !w.query_id.is_empty() && w.query_id.len() < 64
}

/// Finds the token and query ID in the JavaScript x.com currently serves.
///
/// x.com/home (with the user's cookies, like any page view) names the main
/// script, a public file on abs.twimg.com. That script holds the token and a
/// table of queries with entries like
/// `queryId:"…",operationName:"GetUsernameAvailabilityAndSuggestions"`.
async fn discover(client: &reqwest::Client, cookie: &str) -> Result<WebApp, String> {
    let get = |url: &str| client.get(url).header("cookie", cookie).send();
    let html = get("https://x.com/home").await.map_err(|e| e.to_string())?.text().await.map_err(|e| e.to_string())?;

    let prefix = "https://abs.twimg.com/responsive-web/client-web/main.";
    let start = html.find(prefix).ok_or("main script not found")?;
    let end = start + html[start..].find(".js").ok_or("main script not found")? + 3;
    let js = client.get(&html[start..end]).send().await.map_err(|e| e.to_string())?.text().await.map_err(|e| e.to_string())?;

    // the token: 21 A's, then letters, digits and %-escapes
    let b = js.find("AAAAAAAAAAAAAAAAAAAAA").ok_or("token not found")?;
    let bearer: String = js[b..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '%').collect();

    // the query ID sits just before its operation name
    let op = js.find(&format!("operationName:\"{OPERATION}\"")).ok_or("query not found")?;
    let before = &js[op.saturating_sub(200)..op];
    let q = before.rfind("queryId:\"").ok_or("query not found")? + "queryId:\"".len();
    let query_id: String = before[q..].chars().take_while(|c| *c != '"').collect();

    let found = WebApp { bearer, query_id };
    if looks_valid(&found) { Ok(found) } else { Err("unexpected script contents".into()) }
}

// ---------------------------------------------------------------- x.com requests

/// Adds the headers x.com expects from a logged-in browser tab.
fn x_request(rb: reqwest::RequestBuilder, web: &WebApp, cookie: &str, ct0: &str) -> reqwest::RequestBuilder {
    rb.header("authorization", format!("Bearer {}", web.bearer))
        .header("x-csrf-token", ct0) // must match the ct0 cookie
        .header("x-twitter-auth-type", "OAuth2Session")
        .header("x-twitter-active-user", "yes")
        .header("x-twitter-client-language", "en")
        .header("cookie", cookie)
        .header("referer", "https://x.com/settings/screen_name")
        .header("origin", "https://x.com")
}

/// Turns a failed send into a short reason the UI can show.
fn send_error(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "timeout".into()
    } else if e.is_builder() {
        // usually a line break or odd character pasted into a cookie
        "bad cookie text".into()
    } else {
        "network".into()
    }
}

#[derive(Serialize)]
struct Profile {
    status: String, // ok | dead | error
    name: String,
    username: String,
    avatar: String,
    detail: String,
}

/// Works out which account the cookies belong to, so the UI can show it.
///
/// X removed the old verify_credentials endpoint, so this uses the account
/// switcher's list instead. It lists every account signed in on the session;
/// the twid cookie ("u=<id>") tells us which one is ours.
#[tauri::command]
async fn verify(http: tauri::State<'_, Http>, live: tauri::State<'_, Live>, cookie: String, ct0: String) -> Result<Profile, String> {
    let out = verify_once(&http.0, &live.current(), &cookie, &ct0).await;
    if out.status == "dead" {
        // a rejected token looks the same as rejected cookies; rule that out first
        if let Some(web) = live.refresh(&http.0, &cookie).await {
            return Ok(verify_once(&http.0, &web, &cookie, &ct0).await);
        }
    }
    Ok(out)
}

async fn verify_once(client: &reqwest::Client, web: &WebApp, cookie: &str, ct0: &str) -> Profile {
    let mut out = Profile { status: "error".into(), name: String::new(), username: String::new(), avatar: String::new(), detail: String::new() };

    let url = "https://x.com/i/api/1.1/account/multi/list.json";
    let res = match x_request(client.get(url), web, cookie, ct0).send().await {
        Ok(r) => r,
        Err(e) => {
            out.detail = send_error(&e);
            return out;
        }
    };
    let code = res.status().as_u16();
    if code == 401 || code == 403 {
        out.status = "dead".into();
        out.detail = format!("http {code}");
        return out;
    }
    let Ok(v) = res.json::<serde_json::Value>().await else {
        out.detail = format!("http {code}");
        return out;
    };

    let my_id = cookie
        .split(';')
        .find_map(|kv| kv.trim().strip_prefix("twid="))
        .map(|t| t.trim_matches('"').replace("%3D", "=").replace("u=", ""));
    let users = v.get("users").and_then(|u| u.as_array()).cloned().unwrap_or_default();
    let field = |u: &serde_json::Value, k: &str| u.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();

    // ours by id if we have twid, otherwise the first account that's still valid
    let me = users
        .iter()
        .find(|u| my_id.as_deref() == Some(field(u, "user_id").as_str()))
        .or_else(|| users.iter().find(|u| u.get("is_auth_valid").and_then(|x| x.as_bool()) == Some(true)))
        .or(users.first());
    let Some(u) = me else {
        out.detail = "no account in session".into();
        return out;
    };

    out.username = field(u, "screen_name");
    out.name = field(u, "name");
    out.avatar = field(u, "avatar_image_url").replace("_normal.", "_200x200.");
    if !out.username.is_empty() {
        out.status = "ok".into();
    }
    out
}

#[derive(Serialize)]
struct Check {
    status: String, // free | taken | limited | dead | outdated | error
    detail: String,
    limit: Option<i64>,
    remaining: Option<i64>,
    reset: Option<i64>, // unix time the 15 minute window resets
}

fn header_num(h: &reqwest::header::HeaderMap, k: &str) -> Option<i64> {
    h.get(k)?.to_str().ok()?.parse().ok()
}

/// Asks x.com whether one username is available.
#[tauri::command]
async fn check(http: tauri::State<'_, Http>, live: tauri::State<'_, Live>, username: String, cookie: String, ct0: String) -> Result<Check, String> {
    let out = check_once(&http.0, &live.current(), &username, &cookie, &ct0).await;
    if out.status == "outdated" || out.status == "dead" {
        // X may have shipped a new build: pick up its values and try once more
        if let Some(web) = live.refresh(&http.0, &cookie).await {
            return Ok(check_once(&http.0, &web, &username, &cookie, &ct0).await);
        }
    }
    Ok(out)
}

async fn check_once(client: &reqwest::Client, web: &WebApp, username: &str, cookie: &str, ct0: &str) -> Check {
    let mut out = Check { status: "error".into(), detail: String::new(), limit: None, remaining: None, reset: None };

    let url = format!("https://x.com/i/api/graphql/{}/{OPERATION}", web.query_id);
    let body = serde_json::json!({
        "variables": { "include_suggestions": false, "session_token": "", "username": username },
        "queryId": web.query_id
    });
    let res = match x_request(client.post(url), web, cookie, ct0).json(&body).send().await {
        Ok(r) => r,
        Err(e) => {
            out.detail = send_error(&e);
            return out;
        }
    };

    // every answer carries the rate limit, even errors
    let h = res.headers();
    out.limit = header_num(h, "x-rate-limit-limit");
    out.remaining = header_num(h, "x-rate-limit-remaining");
    out.reset = header_num(h, "x-rate-limit-reset");

    let code = res.status().as_u16();
    match code {
        429 => {
            out.status = "limited".into();
            out.remaining = Some(0);
            return out;
        }
        401 | 403 => {
            out.status = "dead".into();
            out.detail = format!("http {code}");
            return out;
        }
        404 => {
            out.status = "outdated".into();
            out.detail = "http 404".into();
            return out;
        }
        _ => {}
    }

    let Ok(v) = res.json::<serde_json::Value>().await else {
        out.detail = format!("http {code}");
        return out;
    };

    if let Some(errs) = v.get("errors").and_then(|e| e.as_array()) {
        let codes: Vec<i64> = errs.iter().filter_map(|e| e.get("code").and_then(|c| c.as_i64())).collect();
        let message: String = errs.first().and_then(|e| e.get("message")).and_then(|m| m.as_str()).unwrap_or("error").to_string();
        if codes.iter().any(|c| matches!(c, 88 | 326 | 429)) {
            out.status = "limited".into();
            out.remaining = Some(0);
        } else if message.contains("Query") {
            // "Query: Unspecified" and friends mean the query ID is stale
            out.status = "outdated".into();
        } else {
            out.detail = message.chars().take(40).collect();
        }
        return out;
    }

    match v.pointer("/data/get_username_availability_and_suggestions/available").and_then(|a| a.as_bool()) {
        Some(true) => out.status = "free".into(),
        Some(false) => out.status = "taken".into(),
        None => out.detail = "no answer".into(),
    }
    out
}

// ---------------------------------------------------------------- local files

fn data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| format!("can't create data folder: {e}"))?;
    Ok(dir)
}

fn data_path(app: &tauri::AppHandle, file: &str) -> Result<PathBuf, String> {
    if !FILES.contains(&file) {
        return Err("not allowed".into());
    }
    Ok(data_dir(app)?.join(file))
}

/// Missing files read as empty, so a first run needs no setup.
#[tauri::command]
fn data_read(app: tauri::AppHandle, file: String) -> Result<String, String> {
    match fs::read_to_string(data_path(&app, &file)?) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("can't read {file}: {e}")),
    }
}

#[tauri::command]
fn data_append(app: tauri::AppHandle, file: String, line: String) -> Result<(), String> {
    let path = data_path(&app, &file)?;
    let mut f = fs::OpenOptions::new().create(true).append(true).open(path).map_err(|e| format!("can't write {file}: {e}"))?;
    writeln!(f, "{}", line.replace('\n', " ")).map_err(|e| format!("can't write {file}: {e}"))
}

/// Writes to a temp file first and then swaps it in, so a crash mid-save
/// can't leave a half-written session.json behind.
#[tauri::command]
fn data_write(app: tauri::AppHandle, file: String, content: String) -> Result<(), String> {
    let path = data_path(&app, &file)?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, content).and_then(|_| fs::rename(&tmp, &path)).map_err(|e| format!("can't save {file}: {e}"))
}

#[tauri::command]
fn open_data_dir(app: tauri::AppHandle) -> Result<(), String> {
    let dir = data_dir(&app)?;
    open_with_system(&dir.to_string_lossy()).map_err(|e| e.to_string())
}

/// Hands a link or folder to the system: browser for links, file manager for folders.
fn open_with_system(url: &str) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    let cmd = "explorer";
    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let cmd = "xdg-open";
    std::process::Command::new(cmd).arg(url).spawn().map(|_| ())
}

#[tauri::command]
fn open_credit(which: usize) -> Result<(), String> {
    let url = CREDIT_URLS.get(which).ok_or("no such link")?;
    open_with_system(url).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- startup

/// The window needs Microsoft's WebView2, which Windows 10/11 almost always
/// has. If it's missing the app would just close, so say why and open the
/// download page instead.
#[cfg(target_os = "windows")]
fn webview_missing() -> bool {
    if tauri::webview_version().is_ok() {
        return false;
    }
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK};
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let text = wide("x sniper needs Microsoft Edge WebView2, which isn't installed on this PC.\n\nThe download page will open now. Install it, then start x sniper again.");
    let title = wide("x sniper");
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONWARNING) };
    let _ = open_with_system("https://developer.microsoft.com/microsoft-edge/webview2/");
    true
}

fn main() {
    #[cfg(target_os = "windows")]
    if webview_missing() {
        return;
    }

    let client = reqwest::Client::builder()
        .user_agent(UA)
        .timeout(Duration::from_secs(25))
        .build()
        .expect("http client");

    tauri::Builder::default()
        .manage(Http(client))
        .setup(|app| {
            let cache = app.path().app_data_dir().ok().map(|d| d.join("x.json"));
            app.manage(Live::load(cache));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![check, verify, data_read, data_append, data_write, open_data_dir, open_credit])
        .run(tauri::generate_context!())
        .expect("error while running x sniper");
}
