"""x sniper, terminal version.

Checks whether X usernames are free, using the same request x.com's own
"change username" page makes. Same settings as the desktop app.

    python x_sniper.py                     run with config.json
    python x_sniper.py --source random     override any setting for one run
    python x_sniper.py --login             paste new cookies
    python x_sniper.py --art               show the picture and exit

Files next to this script:
    config.json    settings (made on first run, safe to edit and share)
    cookies.json   your X login, keep this private
    hits.txt       free names
    checked.txt    every name checked, so a restart picks up where it left off

Needs Python 3.9+ and nothing else.
"""

from __future__ import annotations

import sys

if sys.version_info < (3, 9):
    sys.exit("x sniper needs Python 3.9 or newer (you have %d.%d)." % sys.version_info[:2])

import argparse
import getpass
import json
import os
import random
import re
import secrets
import time
import urllib.error
import urllib.parse
import urllib.request
from collections import deque
from datetime import datetime
from pathlib import Path

HERE = Path(__file__).resolve().parent
CONFIG = HERE / "config.json"
COOKIES = HERE / "cookies.json"
HITS = HERE / "hits.txt"
CHECKED = HERE / "checked.txt"
ART = HERE / "sniper.txt"
WEBAPP = HERE / "x.json"

# What x.com's own "change username" page sends: the web app's public token
# (every browser has the same one, so it isn't a secret; your login is the
# cookies) and the ID of the username query. Both live in x.com's JavaScript
# and can change when X ships a new build. These are the values at release
# time; when they stop working the sniper reads the current ones from x.com
# (see XClient.refresh) and keeps them in x.json.
DEFAULT_WEBAPP = {
    "bearer": "AAAAAAAAAAAAAAAAAAAAANRILgAAAAAAnNwIzUejRCOuH5E6I8xnZz4puTs%3D"
              "1Zv7ttfk8LF81IUq16cHjhLTvJu4FA33AGWWjCpTnA",
    "query_id": "1bMz-9lPrmIXrhFmXntTHw",
}
OPERATION = "GetUsernameAvailabilityAndSuggestions"
ACCOUNTS_URL = "https://x.com/i/api/1.1/account/multi/list.json"
REDISCOVER_AFTER = 600  # seconds between lookups, even if checks keep failing
UA = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:150.0) Gecko/20100101 Firefox/150.0"

DEFAULTS = {
    "source": "dark",    # dark | dictionary | random
    "min": 5,            # shortest name, 4-15
    "max": 15,           # longest name, 4-15
    "chars": "a1",       # random names: a = letters, a1 = + digits, a1_ = + underscore
    "hits_only": False,  # only print free names
    "min_delay": 3.0,    # never check faster than this, in seconds
}
SOURCES = ("dark", "dictionary", "random")
CHARSETS = {
    "a": "abcdefghijklmnopqrstuvwxyz",
    "a1": "abcdefghijklmnopqrstuvwxyz0123456789",
    "a1_": "abcdefghijklmnopqrstuvwxyz0123456789_",
}

# ---------------------------------------------------------------- terminal

os.system("")  # makes the Windows console understand colour codes
for _stream in (sys.stdout, sys.stderr):
    try:
        _stream.reconfigure(encoding="utf-8")
    except Exception:
        pass

if sys.stdout.isatty() and not os.environ.get("NO_COLOR"):
    DIM, BOLD, YEL, RED, RST = "\033[2m", "\033[1m", "\033[33m", "\033[31m", "\033[0m"
else:
    DIM = BOLD = YEL = RED = RST = ""

BANNER = r"""
 __  __           _
 \ \/ /   ___ _ _(_)_ __  ___ _ _
  >  <   (_-<| ' \ | '_ \/ -_) '_|
 /_/\_\  /__/|_||_|_| .__/\___|_|
                    |_|
"""


def say(text: str = "") -> None:
    print("  " + text if text else "")


def fail(text: str) -> None:
    """Prints a problem and exits. Used for anything the user has to fix."""
    say(f"{RED}x{RST} {text}")
    sys.exit(1)


def fmt_secs(s: float) -> str:
    s = max(0, int(s))
    return f"{s // 60}m{s % 60:02d}s" if s >= 60 else f"{s}s"


class Screen:
    """Result lines scroll up; one status line stays pinned under them."""

    def __init__(self) -> None:
        self.status = ""
        self.live = sys.stdout.isatty()

    def line(self, text: str) -> None:
        if self.live:
            sys.stdout.write("\r\033[K")
        sys.stdout.write("  " + text + "\n")
        self._draw()

    def set_status(self, text: str) -> None:
        self.status = text
        if self.live:
            sys.stdout.write("\r\033[K")
            self._draw()

    def _draw(self) -> None:
        if self.live:
            sys.stdout.write("  " + self.status)
        sys.stdout.flush()


# ---------------------------------------------------------------- files


def read_json(path: Path, what: str):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        return None
    except json.JSONDecodeError as e:
        fail(f"{path.name} isn't valid JSON ({e.msg}, line {e.lineno}). Fix it or delete it to {what}.")
    except OSError as e:
        fail(f"can't read {path.name}: {e}")


def load_config() -> dict:
    """Reads config.json, filling in anything missing. Writes defaults on first run."""
    saved = read_json(CONFIG, "start with default settings")
    if saved is None:
        CONFIG.write_text(json.dumps(DEFAULTS, indent=2) + "\n", encoding="utf-8")
        say(f"{DIM}made {CONFIG.name} with default settings{RST}")
        return dict(DEFAULTS)
    if not isinstance(saved, dict):
        fail(f"{CONFIG.name} should be an object like {{\"source\": \"dark\"}}. Delete it to start over.")
    return {**DEFAULTS, **saved}


def cookie_jar(raw) -> dict:
    """Accepts a browser-extension export ([{name, value}, ...]), the same
    wrapped in {"cookies": [...]}, or a plain {name: value} object."""
    if isinstance(raw, dict) and isinstance(raw.get("cookies"), list):
        raw = raw["cookies"]
    if isinstance(raw, list):
        return {c["name"]: str(c.get("value", "")) for c in raw if isinstance(c, dict) and c.get("name")}
    if isinstance(raw, dict):
        return {str(k): str(v) for k, v in raw.items()}
    return {}


def ask_cookies() -> dict:
    """Asks for the login cookies and saves them to cookies.json."""
    say("Your X login is two cookies from a logged-in x.com tab:")
    say(f"{DIM}F12 > Application > Cookies > https://x.com > copy auth_token and ct0{RST}")
    say(f"{DIM}or paste a whole cookie export as JSON on one line.{RST}")
    say()
    first = getpass.getpass("  auth_token (or JSON): ").strip()
    if first.startswith(("{", "[")):
        try:
            jar = cookie_jar(json.loads(first))
        except json.JSONDecodeError:
            fail("that isn't valid JSON.")
    else:
        jar = {"auth_token": first, "ct0": getpass.getpass("  ct0: ").strip()}
    if not jar.get("auth_token") or not jar.get("ct0"):
        fail("both auth_token and ct0 are needed.")
    try:
        COOKIES.write_text(json.dumps(jar), encoding="utf-8")
    except OSError as e:
        fail(f"can't save {COOKIES.name}: {e}")
    say(f"{DIM}saved to {COOKIES.name}. Keep that file private.{RST}")
    say()
    return jar


def load_cookies(force_ask: bool) -> dict:
    raw = None if force_ask else read_json(COOKIES, "log in again")
    if raw is None:
        return ask_cookies()
    jar = cookie_jar(raw)
    if not jar.get("auth_token") or not jar.get("ct0"):
        fail(f"{COOKIES.name} has no auth_token and ct0. Run with --login to paste them again.")
    return jar


def read_names(path: Path) -> set[str]:
    try:
        text = path.read_text(encoding="utf-8")
    except FileNotFoundError:
        return set()
    return {ln.split("\t")[0].strip().lower() for ln in text.splitlines() if ln.strip()}


# ---------------------------------------------------------------- x.com


class SessionDead(Exception):
    """X rejected the cookies."""


class Outdated(Exception):
    """X changed its username check; this version needs updating."""


def webapp_valid(w) -> bool:
    return (isinstance(w, dict) and str(w.get("bearer", "")).startswith("A" * 21) and len(w["bearer"]) > 60
            and 0 < len(str(w.get("query_id", ""))) < 64)


def load_webapp() -> dict:
    try:
        saved = json.loads(WEBAPP.read_text(encoding="utf-8"))
        if webapp_valid(saved):
            return {"bearer": saved["bearer"], "query_id": saved["query_id"]}
    except (OSError, ValueError):
        pass
    return dict(DEFAULT_WEBAPP)


def discover_webapp(cookie: str) -> dict | None:
    """Finds the token and query ID in the JavaScript x.com currently serves.

    x.com/home (with your cookies, like any page view) names the main script,
    a public file on abs.twimg.com. That script holds the token and a table of
    queries with entries like queryId:"…",operationName:"GetUsername…".
    """
    def get(url: str, headers: dict) -> str:
        req = urllib.request.Request(url, headers={"User-Agent": UA, **headers})
        with urllib.request.urlopen(req, timeout=30) as resp:
            return resp.read().decode("utf-8", "replace")

    try:
        html = get("https://x.com/home", {"Cookie": cookie})
        m = re.search(r'https://abs\.twimg\.com/responsive-web/client-web/main\.[\w.]+?\.js', html)
        js = get(m.group(0), {}) if m else ""
    except Exception:
        return None
    bearer = re.search(r"A{21}[A-Za-z0-9%]+", js)
    query = re.search(r'queryId:"([^"]+)",operationName:"' + OPERATION + '"', js)
    found = {"bearer": bearer.group(0) if bearer else "", "query_id": query.group(1) if query else ""}
    return found if webapp_valid(found) else None


class XClient:
    def __init__(self, jar: dict) -> None:
        self.web = load_webapp()
        self.looked_up = 0.0
        self.headers = {
            "User-Agent": UA,
            "Accept": "*/*",
            "Content-Type": "application/json",
            "x-csrf-token": jar["ct0"],  # must match the ct0 cookie
            "x-twitter-auth-type": "OAuth2Session",
            "x-twitter-active-user": "yes",
            "x-twitter-client-language": "en",
            "Cookie": "; ".join(f"{k}={str(v).replace(';', '')}" for k, v in jar.items()),
            "Referer": "https://x.com/settings/screen_name",
            "Origin": "https://x.com",
        }
        twid = urllib.parse.unquote(jar.get("twid", "")).strip('"')
        self.my_id = twid[2:] if twid.startswith("u=") else ""
        # what x.com says about the rate limit; 100 per 15 minutes in practice
        self.limit = 100
        self.remaining = 100
        self.reset_at = time.time() + 900

    def refresh(self) -> bool:
        """Picks up x.com's current token and query ID. True if they changed,
        meaning a failed request is worth trying again."""
        if time.time() - self.looked_up < REDISCOVER_AFTER:
            return False
        self.looked_up = time.time()
        found = discover_webapp(self.headers["Cookie"])
        if not found or found == self.web:
            return False
        self.web = found
        try:
            WEBAPP.write_text(json.dumps(found, indent=2), encoding="utf-8")
        except OSError:
            pass  # still works this run, it just looks them up again next time
        return True

    def _send(self, url: str, body: dict | None = None):
        data = json.dumps(body).encode() if body is not None else None
        headers = {**self.headers, "authorization": "Bearer " + self.web["bearer"]}
        req = urllib.request.Request(url, data=data, method="POST" if data else "GET", headers=headers)
        return urllib.request.urlopen(req, timeout=25)

    def _read_limits(self, headers) -> None:
        try:
            self.limit = int(headers.get("x-rate-limit-limit", self.limit))
            self.remaining = int(headers.get("x-rate-limit-remaining", self.remaining))
            self.reset_at = float(headers.get("x-rate-limit-reset", self.reset_at))
        except (TypeError, ValueError):
            pass

    def whoami(self) -> str | None:
        """@handle of the account the cookies belong to, None if X can't be reached."""
        try:
            return self._whoami()
        except SessionDead:
            # a rejected token looks the same as rejected cookies; rule that out first
            if self.refresh():
                return self._whoami()
            raise

    def _whoami(self) -> str | None:
        try:
            with self._send(ACCOUNTS_URL) as resp:
                users = json.loads(resp.read().decode("utf-8", "replace")).get("users") or []
        except urllib.error.HTTPError as e:
            if e.code in (401, 403):
                raise SessionDead from None
            return None
        except Exception:
            return None
        mine = [u for u in users if u.get("user_id") == self.my_id] or [u for u in users if u.get("is_auth_valid")] or users
        return mine[0].get("screen_name") if mine else None

    def check(self, name: str) -> tuple[str, str]:
        """Returns (status, detail). status is free, taken, limited or error."""
        try:
            return self._check(name)
        except (SessionDead, Outdated):
            # X may have shipped a new build: pick up its values and try once more
            if self.refresh():
                return self._check(name)
            raise

    def _check(self, name: str) -> tuple[str, str]:
        query_id = self.web["query_id"]
        url = f"https://x.com/i/api/graphql/{query_id}/{OPERATION}"
        body = {"variables": {"include_suggestions": False, "session_token": "", "username": name}, "queryId": query_id}
        try:
            with self._send(url, body) as resp:
                self._read_limits(resp.headers)
                data = json.loads(resp.read().decode("utf-8", "replace"))
        except urllib.error.HTTPError as e:
            self._read_limits(e.headers)
            if e.code == 429:
                self.remaining = 0
                return "limited", "429"
            if e.code in (401, 403):
                raise SessionDead from None
            if e.code == 404:
                raise Outdated from None
            return "error", f"http {e.code}"
        except (urllib.error.URLError, TimeoutError, ConnectionError, OSError):
            return "error", "network"
        except json.JSONDecodeError:
            return "error", "bad answer"

        if data.get("errors"):
            codes = {err.get("code") for err in data["errors"] if isinstance(err, dict)}
            message = str(data["errors"][0].get("message", "error"))
            if codes & {88, 326, 429}:
                self.remaining = 0
                return "limited", "rate limit"
            if "Query" in message:
                raise Outdated
            return "error", message[:40]
        node = (data.get("data") or {}).get("get_username_availability_and_suggestions") or {}
        if node.get("available") is True:
            return "free", ""
        if node.get("available") is False:
            return "taken", ""
        return "error", "no answer"

    def seconds_until_next(self, min_delay: float) -> float:
        """Spreads what's left of the 15 minute window evenly, so we never hit
        the limit head-on. The small random extra keeps it from looking robotic."""
        left = self.reset_at - time.time()
        if self.remaining <= 0:
            return max(left, 0) + 3
        return max(min_delay, left / self.remaining) + random.uniform(0.3, 1.5)


# ---------------------------------------------------------------- names


def name_source(cfg: dict):
    """Returns (next_name function, how many names are queued or None for random)."""
    lo = max(4, min(15, int(cfg["min"])))
    hi = max(lo, min(15, int(cfg["max"])))
    done = read_names(CHECKED) | read_names(HITS)

    if cfg["source"] == "random":
        charset = CHARSETS.get(cfg["chars"], CHARSETS["a1"])

        def random_name():
            for _ in range(200):
                name = "".join(secrets.choice(charset) for _ in range(random.randint(lo, hi)))
                if name not in done and not name.startswith("_") and not name.endswith("_"):
                    done.add(name)
                    return name
            return None  # the range is so small everything's been tried

        return random_name, None

    # the download has the lists next to the script; a git checkout has them in ../wordlists
    filename = f"{cfg['source']}.tsv"
    path = next((p for p in (HERE / filename, HERE.parent / "wordlists" / filename) if p.exists()), None)
    if path is None:
        fail(f"{filename} is missing. It ships next to x_sniper.py; download the cli again.")
    try:
        lines = path.read_text(encoding="utf-8").splitlines()
    except OSError as e:
        fail(f"can't read {filename}: {e}")

    # name <TAB> category <TAB> weight. Weighted shuffle without repeats:
    # each name gets a random key, bigger weights tend to get bigger keys.
    rng = random.Random()
    pool = []
    for ln in lines:
        parts = ln.split("\t")
        name = parts[0].strip().lower()
        if lo <= len(name) <= hi and name not in done:
            weight = float(parts[2]) if len(parts) > 2 and parts[2] else 1.0
            pool.append((rng.random() ** (1.0 / max(weight, 0.01)), name))
    pool.sort(reverse=True)
    queue = deque(name for _, name in pool)
    return (lambda: queue.popleft() if queue else None), queue


# ---------------------------------------------------------------- main


def parse_args():
    ap = argparse.ArgumentParser(description="Checks whether X usernames are free. Settings live in config.json.")
    ap.add_argument("--source", choices=SOURCES, help="dark words, full dictionary, or random strings")
    ap.add_argument("--min", type=int, help="shortest name (4-15)")
    ap.add_argument("--max", type=int, help="longest name (4-15)")
    ap.add_argument("--chars", choices=tuple(CHARSETS), help="characters for random names")
    ap.add_argument("--hits-only", action="store_true", default=None, help="only print free names")
    ap.add_argument("--login", action="store_true", help="paste new cookies")
    ap.add_argument("--art", action="store_true", help="show the picture and exit")
    return ap.parse_args()


def main() -> None:
    args = parse_args()
    if args.art:
        print(ART.read_text(encoding="utf-8") if ART.exists() else "sniper.txt is missing")
        return

    print(BANNER)
    cfg = load_config()
    for key in ("source", "min", "max", "chars", "hits_only"):
        value = getattr(args, key)
        if value is not None:
            cfg[key] = value
    if cfg["source"] not in SOURCES:
        fail(f"source in {CONFIG.name} should be one of: {', '.join(SOURCES)}")

    client = XClient(load_cookies(args.login))
    try:
        me = client.whoami()
    except SessionDead:
        fail(f"X didn't accept the cookies in {COOKIES.name}. Run with --login and paste fresh ones.")
    say(f"signed in as {BOLD}@{me}{RST}" if me else f"{YEL}!{RST} couldn't reach X to confirm the session, trying anyway")

    next_name, queue = name_source(cfg)
    lo, hi = cfg["min"], cfg["max"]
    what = f"random {cfg['chars']}" if queue is None else f"{len(queue):,} {cfg['source']} names"
    say(f"{DIM}{what}, {lo}-{hi} letters · about 100 checks per 15 min · ctrl+c to stop{RST}")
    say()

    screen = Screen()
    stats = {"checked": 0, "free": 0}
    tries: dict[str, int] = {}
    retry: deque = deque()
    offline = 0
    started = time.time()

    def status(next_in: float) -> str:
        left = f"{len(queue):,} left" if queue is not None else "random"
        reset_in = fmt_secs(client.reset_at - time.time())
        return (f"{DIM}[{RST} {stats['checked']} checked {DIM}·{RST} {BOLD}{stats['free']} free{RST} {DIM}·{RST} "
                f"{left} {DIM}·{RST} {client.remaining}/{client.limit} {DIM}resets {reset_in} ·{RST} next {fmt_secs(next_in)} {DIM}]{RST}")

    def wait(seconds: float) -> None:
        end = time.time() + seconds
        while (left := end - time.time()) > 0:
            screen.set_status(status(left))
            time.sleep(min(1.0, left))

    try:
        hits_file = HITS.open("a", encoding="utf-8")
        log_file = CHECKED.open("a", encoding="utf-8")
    except OSError as e:
        fail(f"can't write results next to the script: {e}")

    try:
        while True:
            name = retry.popleft() if retry else next_name()
            if name is None:
                screen.line(f"{DIM}went through every name in this list{RST}")
                break
            screen.set_status(status(0) + f" {DIM}checking{RST} {name}")
            result, detail = client.check(name)
            stamp = f"{DIM}{datetime.now():%H:%M:%S}{RST}"

            if result in ("limited", "error"):
                tries[name] = tries.get(name, 0) + 1
                if tries[name] <= 3:
                    retry.appendleft(name) if result == "limited" else retry.append(name)
                if result == "limited":
                    screen.line(f"{stamp}  {YEL}!{RST}  rate limited, waiting for the reset")
                elif detail == "network":
                    offline += 1
                    if offline >= 3:
                        screen.line(f"{stamp}  {YEL}!{RST}  no connection to X, retrying in 30s")
                        wait(30)
                        continue
                elif not cfg["hits_only"]:
                    screen.line(f"{stamp}  {YEL}?{RST}  {name:<16}{YEL}{detail}{RST}")
            else:
                offline = 0
                stats["checked"] += 1
                log_file.write(f"{name}\t{result}\n")
                log_file.flush()
                if result == "free":
                    stats["free"] += 1
                    hits_file.write(f"{name}\t{cfg['source']}\t{datetime.now().isoformat(timespec='seconds')}\n")
                    hits_file.flush()
                    screen.line(f"{stamp}  {BOLD}+  {name:<16}free{RST}")
                elif not cfg["hits_only"]:
                    screen.line(f"{stamp}  {DIM}-  {name:<16}taken{RST}")

            wait(client.seconds_until_next(float(cfg["min_delay"])))
    except SessionDead:
        screen.line(f"{RED}x{RST} X stopped accepting this session. Run with --login and paste fresh cookies.")
    except Outdated:
        screen.line(f"{RED}x{RST} X changed how its username check works and the new one couldn't be found. Get the latest x sniper.")
    except KeyboardInterrupt:
        pass
    finally:
        hits_file.close()
        log_file.close()
        if screen.live:
            sys.stdout.write("\r\033[K")
        minutes = (time.time() - started) / 60
        say()
        say(f"{stats['checked']} checked in {minutes:.0f}m · {BOLD}{stats['free']} free{RST}" +
            (f" · saved in {HITS.name}" if stats["free"] else ""))


if __name__ == "__main__":
    main()
