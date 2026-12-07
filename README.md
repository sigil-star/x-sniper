# x sniper

Checks whether X (Twitter) usernames are free, using the same availability
check x.com's own "change username" page uses. It runs at the pace X allows
and tells you the moment a name comes back free.

made by loopy · [vain.bio/1](https://vain.bio/1) · [x.com/s_xists](https://x.com/s_xists)

## Download

From [dsk.wtf/xsniper](https://dsk.wtf/xsniper) or the [latest release](../../releases/latest):

| file | what it is |
|---|---|
| `x-sniper.exe` | Desktop app for Windows 10/11. One file, nothing to install. |
| `x-sniper-cli.zip` | Terminal version. Unzip and double-click `run.bat` (Windows) or run `./run.sh` (macOS/Linux). |

Or read the code first: everything that runs is in this repo.

## Your session

x sniper checks names as you, so it needs your X login cookies:

1. Open x.com in your browser, logged in.
2. Press F12 → Application (Chrome/Edge) or Storage (Firefox) → Cookies → `https://x.com`.
3. Copy the values of `auth_token` and `ct0`.

You can also paste a whole cookie export as JSON, either the
`[{"name": ..., "value": ...}]` list that cookie extensions export or a plain
`{"auth_token": ..., "ct0": ...}` object.

**These cookies are your login.** Anyone who has them can use your account. They
only ever leave your computer to go to x.com. Don't send them to anyone or post
screenshots with them in.

- app: saved in `%APPDATA%\app.xsniper.desktop\session.json`. Settings → Clear session deletes them.
- cli: saved in `cookies.json` next to the script. Delete the file to forget them.

## Desktop app

Settings → paste your cookies → Save. The top left then shows the account
they belong to. Press Start.

- **Names**: *Dark words* (about 34k hand-picked dark and fantasy words and
  compounds), *Dictionary* (about 244k English words from NLTK) or *Random* (strings of a–z,
  digits and underscores, your choice).
- **Length**: any range from 4 to 15.
- The picture stays grey until a free name turns up.
- Free names go to the Hits tab; click one to copy it. Everything is also saved
  in the data folder (Hits → Open data folder), and a restart carries on where
  it stopped.

## Terminal version

```
run.bat                              Windows (finds Python, offers to install it)
./run.sh                             macOS / Linux
python x_sniper.py --source random   override a setting for one run
python x_sniper.py --login           paste new cookies
python x_sniper.py --help            everything else
```

Settings live in `config.json` (made on first run), same as the app:

| key | values | default |
|---|---|---|
| `source` | `dark`, `dictionary`, `random` | `dark` |
| `min`, `max` | 4 to 15 | 5, 15 |
| `chars` | `a` (letters), `a1` (+ digits), `a1_` (+ underscore), for `random` | `a1` |
| `hits_only` | `true` prints only free names | `false` |
| `min_delay` | fewest seconds between checks | `3` |

Free names go to `hits.txt`, every answer to `checked.txt`.

## Speed

X allows about **100 checks per 15 minutes per account**, so roughly 400 names an
hour. Both versions spread the checks evenly instead of bursting, which keeps the
session out of trouble. Running the app and the cli on the same account splits
the same 100.

## When X updates its site

When X ships a new version of its site, the token and query ID x sniper uses
can change. Both versions then read the current ones from x.com's own scripts,
save them in `x.json` and carry on, so you don't need a new x sniper for that.

## When something goes wrong

| you see | what it means |
|---|---|
| Session expired / X didn't accept the cookies | Log in to x.com again and copy fresh cookies. |
| X changed how its username check works | X updated its site and x sniper couldn't find the new check by itself. Get the newest x sniper. |
| Rate limited, waiting for the reset | Normal. It continues by itself when the window resets. |
| No connection to X, retrying | Your internet dropped. It retries every 30 seconds. |
| The app says WebView2 is missing | Rare on Windows 10/11. Install it from the page that opens, then start again. |
| A free name won't save in X's settings | X reserves some names (very short ones, famous ones). Its check can still call them free. |

## Building it yourself

Needs [Rust](https://rustup.rs). From the repo:

```
powershell -ExecutionPolicy Bypass -File tools\package.ps1
```

That puts `x-sniper.exe` and `x-sniper-cli.zip` in `dist/`. To rebuild the
dictionary list from NLTK: `python tools/build_wordlists.py` (installs nltk and its
corpora if needed).

```
app/        desktop app (Tauri): src-tauri/ is the Rust side, ui/ the window
cli/        terminal version and its launchers
wordlists/  the name lists both versions read
tools/      list builder and release packaging
site/       points to the download page at dsk.wtf/xsniper
```

## Using the code

MIT licensed: use it, change it, build on it, ship your own version. Keep the
[LICENSE](LICENSE) file with it and credit loopy
([vain.bio/1](https://vain.bio/1)) somewhere people will see it.

## Fair warning

Automated checking is against X's rules. Accounts that do a lot of it can get
limited or locked. Use a session you're fine risking.
