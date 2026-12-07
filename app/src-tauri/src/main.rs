// x sniper, desktop version.
//
// The window is a small web page (../ui). That page runs the checking loop;
// this file only does what a web page can't: talk to x.com without CORS
// getting in the way, and read/write a few files in the app's data folder.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use std::{fs, io::Write, path::PathBuf, time::Duration};
use tauri::Manager;

// The request x.com's own "change username" page makes. If X ships a new web
// build this ID can change; checks then come back as "outdated".
const QUERY_ID: &str = "1bMz-9lPrmIXrhFmXntTHw";

// Public token of the x.com web app. Every visitor's browser sends the same one,
// so it isn't a secret. Your login is the cookies, which the UI passes in.
const BEARER: &str = "Bearer AAAAAAAAAAAAAAAAAAAAANRILgAAAAAAnNwIzUejRCOuH5E6I8xnZz4puTs%3D1Zv7ttfk8LF81IUq16cHjhLTvJu4FA33AGWWjCpTnA";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:150.0) Gecko/20100101 Firefox/150.0";

// The only files the UI may read or write, all inside the app's data folder.
const FILES: [&str; 3] = ["hits.txt", "checked.txt", "session.json"];

// Links shown in the credits popup. Fixed here so the page can't open anything else.
const CREDIT_URLS: [&str; 2] = ["https://vain.bio/1", "https://x.com/s_xists"];

struct Http(reqwest::Client);

// ---------------------------------------------------------------- x.com

/// Adds the headers x.com expects from a logged-in browser tab.
fn x_request(rb: reqwest::RequestBuilder, cookie: &str, ct0: &str) -> reqwest::RequestBuilder {
    rb.header("authorization", BEARER)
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
async fn verify(http: tauri::State<'_, Http>, cookie: String, ct0: String) -> Result<Profile, String> {
    let mut out = Profile { status: "error".into(), name: String::new(), username: String::new(), avatar: String::new(), detail: String::new() };

    let url = "https://x.com/i/api/1.1/account/multi/list.json";
    let res = match x_request(http.0.get(url), &cookie, &ct0).send().await {
        Ok(r) => r,
        Err(e) => {
            out.detail = send_error(&e);
            return Ok(out);
        }
    };
    let code = res.status().as_u16();
    if code == 401 || code == 403 {
        out.status = "dead".into();
        out.detail = format!("http {code}");
        return Ok(out);
    }
    let Ok(v) = res.json::<serde_json::Value>().await else {
        out.detail = format!("http {code}");
        return Ok(out);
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
        return Ok(out);
    };

    out.username = field(u, "screen_name");
    out.name = field(u, "name");
    out.avatar = field(u, "avatar_image_url").replace("_normal.", "_200x200.");
    if !out.username.is_empty() {
        out.status = "ok".into();
    }
    Ok(out)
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
async fn check(http: tauri::State<'_, Http>, username: String, cookie: String, ct0: String) -> Result<Check, String> {
    let mut out = Check { status: "error".into(), detail: String::new(), limit: None, remaining: None, reset: None };

    let url = format!("https://x.com/i/api/graphql/{QUERY_ID}/GetUsernameAvailabilityAndSuggestions");
    let body = serde_json::json!({
        "variables": { "include_suggestions": false, "session_token": "", "username": username },
        "queryId": QUERY_ID
    });
    let res = match x_request(http.0.post(url), &cookie, &ct0).json(&body).send().await {
        Ok(r) => r,
        Err(e) => {
            out.detail = send_error(&e);
            return Ok(out);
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
            return Ok(out);
        }
        401 | 403 => {
            out.status = "dead".into();
            out.detail = format!("http {code}");
            return Ok(out);
        }
        404 => {
            out.status = "outdated".into();
            out.detail = "http 404".into();
            return Ok(out);
        }
        _ => {}
    }

    let Ok(v) = res.json::<serde_json::Value>().await else {
        out.detail = format!("http {code}");
        return Ok(out);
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
        return Ok(out);
    }

    match v.pointer("/data/get_username_availability_and_suggestions/available").and_then(|a| a.as_bool()) {
        Some(true) => out.status = "free".into(),
        Some(false) => out.status = "taken".into(),
        None => out.detail = "no answer".into(),
    }
    Ok(out)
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
        .invoke_handler(tauri::generate_handler![check, verify, data_read, data_append, data_write, open_data_dir, open_credit])
        .run(tauri::generate_context!())
        .expect("error while running x sniper");
}
