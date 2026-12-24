<br/>
<p align="center">
  <img src="https://github.com/user-attachments/assets/a9b7fc5d-66d2-4e4d-827d-5885e77b7c78" alt="Removarr Logo" width="250px" height="250px"/>
  <h2 align="center">Removarr</h2>
</p>
<p align="center">
  <a href="https://github.com/garnajee/removarr/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/garnajee/removarr/ci.yml?branch=main&label=build" alt="Build"></a>
  <a href="https://github.com/garnajee/removarr/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/garnajee/removarr/release.yml?label=image" alt="Image"></a>
  <a href="https://github.com/garnajee/removarr/pkgs/container/removarr"><img src="https://img.shields.io/github/v/tag/garnajee/removarr?sort=semver&label=version" alt="Version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/garnajee/removarr?color=blue" alt="License"></a>
  <br/>
  <a href="https://github.com/garnajee/removarr/issues"><img src="https://img.shields.io/github/issues/garnajee/removarr" alt="Issues"></a>
  <a href="https://github.com/garnajee/removarr/graphs/contributors"><img src="https://img.shields.io/github/contributors/garnajee/removarr?color=dark-green" alt="Contributors"></a>
  <a href="https://github.com/garnajee/removarr/commits/main"><img src="https://img.shields.io/github/last-commit/garnajee/removarr" alt="Last commit"></a>
  <a href="https://github.com/garnajee/removarr/stargazers"><img src="https://img.shields.io/github/stars/garnajee/removarr?style=social" alt="Stars"></a>
  <br/>
  <a href="https://github.com/garnajee/removarr/issues/new?template=bug_report.md"><img src="https://img.shields.io/badge/report-issue-red" alt="Report an issue"></a>
  <a href="https://github.com/garnajee/removarr/issues/new?template=feature_request.md"><img src="https://img.shields.io/badge/request-feature-fuchsia" alt="Request a feature"></a>
</p>

Removarr audits the storage shared by **qBittorrent**, **Sonarr**, **Radarr** and **Jellyfin**. Then it helps you
clean it up safely.

It finds missing hardlinks, duplicates, stalled downloads, orphans, junk files and permission problems. Each fix is a
plan you review and approve. Nothing changes on disk without your approval. By default it runs as a **dry run**: it
changes nothing at all.

One small Docker image, non-root, for `amd64` and `arm64`. Written in Rust.

## Contents

- [What it does](#what-it-does)
- [Screenshots](#screenshots)
- [Safety](#safety)
- [Install with Docker Compose (recommended)](#install-with-docker-compose-recommended)
- [First dry run](#first-dry-run)
- [Going live](#going-live)
- [Other installs](#other-installs)
- [Configuration](#configuration)
- [Reverse proxy](#reverse-proxy)
- [Operations](#operations)
- [Known limitations](#known-limitations)
- [Development](#development)
- [License](#license)

## What it does

1. **Scans** your folders (completed downloads, incomplete downloads, media library). It also reads the qBittorrent,
   Sonarr, Radarr and Jellyfin APIs.
2. **Finds issues:**

   | Issue | Meaning |
   |---|---|
   | Missing hardlinks | A download and its library copy are two files instead of one hardlinked file |
   | Duplicates | Byte-identical copies, proven by a full comparison |
   | Stalled downloads, incomplete orphans | Incomplete data that is stuck, or belongs to no torrent |
   | Completed orphans, unmapped torrents | Completed data that no torrent or path mapping explains |
   | Torrents with missing files, protected torrents | Torrents in a state that blocks any action |
   | ARR queue | Sonarr or Radarr queue items that need attention |
   | Junk files, symlinks, permissions | Leftovers, links, files or folders removarr's user cannot read or change |
   | Media without source | Library files with no download (information only, never deleted) |

3. **Plans.** You pick issues. Removarr builds a plan that shows every action and the space it frees.
4. **Executes** the plan once you approve it, step by step, then checks the result.
5. **Reports** history, freed space and statistics.

## Screenshots

Taken from the [demo environment](#development) (synthetic data, dry run).

<table>
  <tr>
    <td width="50%"><img src="https://github.com/user-attachments/assets/066d101b-3942-4caa-9463-fd0e82d5402c" alt="Dashboard: overall status, scan, space and issues by category"></td>
    <td width="50%"><img src="https://github.com/user-attachments/assets/dcc35f85-ced4-4a98-aa07-73b1a3c8169b" alt="Issue list: filters, label legend, actions on top, advice and blockers per item"></td>
  </tr>
  <tr>
    <td align="center"><b>Dashboard</b>: overall status, scan, space, issues by category</td>
    <td align="center"><b>Issue list</b>: filters, legend, actions on top, advice and blockers</td>
  </tr>
  <tr>
    <td><img src="https://github.com/user-attachments/assets/9df6f340-7b2f-47a6-90e6-42d32ae91317" alt="Issue detail: recommended action, blockers, summary, paths and torrents"></td>
    <td><img src="https://github.com/user-attachments/assets/1bc3e6de-ead2-4a7b-82e9-506d621fb69d" alt="Glossary: every term and action, searchable"></td>
  </tr>
  <tr>
    <td align="center"><b>Issue detail</b>: recommended action, blockers, evidence</td>
    <td align="center"><b>Glossary</b>: every term and action, searchable</td>
  </tr>
</table>

<p align="center">
  <img src="https://github.com/user-attachments/assets/f8a6b12e-0aad-467f-89ec-62eaff38dfd6" alt="Issue list on a phone" width="300"><br>
  <b>On a phone</b>
</p>

## Safety

- **Dry run by default** (`REMOVARR_DRY_RUN=true`). The real code runs, but nothing is changed.
- **Nothing happens without your approval.** Plans expire. Approving one needs an explicit confirmation.
- **Hardlinks are proven:** same device and inode. Never guessed from a name or a link count.
- **Duplicates are proven** by a full byte comparison before anything is replaced.
- **Torrents are removed with `deleteFiles=false` only.** Sonarr and Radarr imports always copy.
- **Your library is never cleaned automatically.** Samples are protected.
- **Torrents are only touched when complete**, and seeding or paused (qBittorrent 4.x or 5.x).
- **Every action is logged before it runs.** An interrupted run is recovered at the next start.
- **Automatic mode is off by default.** When on, it stops at the first doubt.
- **Only your declared folders are scanned.** Anything unclear is refused.

## Install with Docker Compose (recommended)

You need Docker with Compose v2: Docker Engine, Docker Desktop, Podman, or Container Manager on a Synology NAS.
You never edit `docker-compose.yml`. All your settings go in `.env`.

### 1. Download the two files

```sh
mkdir removarr && cd removarr
curl -fsSLO https://raw.githubusercontent.com/garnajee/removarr/main/docker-compose.yml
curl -fsSL https://raw.githubusercontent.com/garnajee/removarr/main/.env.example -o .env
```

### 2. Fill in `.env`

Open `.env`. Fill in sections 1 to 4. Each line is explained in the file.

**1. Who runs removarr.** The owner of your media files. Run `id -u` and `id -g` as that user.

```sh
UID=1026
GID=100
```

**2. Your folders.** Your downloads and your media must share **one parent folder**. Removarr mounts it once, at
`/data`. That is what makes hardlinks possible: they fail between two separate mounts.

Give the parent folder, then the folders inside it. Example for this layout:

```text
/volume3/chill/            <- DATA_DIR
├── completed/             <- COMPLETED_DIR
├── incomplete/            <- INCOMPLETE_DIR (optional)
└── medias/                <- MEDIA_DIR
    ├── films/
    └── series/
```

```sh
DATA_DIR=/volume3/chill
COMPLETED_DIR=completed
INCOMPLETE_DIR=incomplete
MEDIA_DIR=medias
CONFIG_DIR=./config
```

`CONFIG_DIR` holds the database. Keep it outside `DATA_DIR`, ideally on an SSD.

**3. Sign-in.** Create the password hash with the image itself. Nothing to install:

```sh
docker run --rm -it ghcr.io/garnajee/removarr hash-password
```

Type your password. Copy the output **between single quotes**, so the `$` signs are kept as they are.
Then create the session key with `openssl rand -hex 64`.

```sh
REMOVARR_PASSWORD_HASH='$argon2id$v=19$m=19456,t=2,p=1$...'
REMOVARR_SESSION_KEY=3f9a...   # the 128 characters from openssl
```

**4. Your apps (optional).** Without them, removarr still audits your disks, but proposes fewer fixes. Give a URL and
a key for each app you use:

```sh
REMOVARR_QBIT_URL=http://192.168.1.10:8080
REMOVARR_QBIT_USERNAME=admin
REMOVARR_QBIT_PASSWORD=...
REMOVARR_SONARR_URL=http://192.168.1.10:8989
REMOVARR_SONARR_API_KEY=...     # Sonarr: Settings > General > API Key
REMOVARR_RADARR_URL=http://192.168.1.10:7878
REMOVARR_RADARR_API_KEY=...     # Radarr: Settings > General > API Key
REMOVARR_JELLYFIN_URL=http://192.168.1.10:8096
REMOVARR_JELLYFIN_API_KEY=...   # Jellyfin: Dashboard > API Keys
```

**Path mappings.** Each app has its own name for your folders. For example, qBittorrent may call
`/volume3/chill/completed` just `/downloads`. Removarr needs the translation, one line per app:

```text
REMOVARR_<APP>_PATH_MAP=FOLDER_IN_THE_APP=FOLDER_IN_REMOVARR
```

The folder in removarr is your path, with `DATA_DIR` replaced by `/data`:

| On your machine | In the app | In removarr | Line to write |
|---|---|---|---|
| `/volume3/chill/completed` | qBittorrent: `/downloads` | `/data/completed` | `REMOVARR_QBIT_PATH_MAP=/downloads=/data/completed` |
| `/volume3/chill/medias/series` | Sonarr: `/tv` | `/data/medias/series` | `REMOVARR_SONARR_PATH_MAP=/tv=/data/medias/series` |
| `/volume3/chill/medias/films` | Radarr: `/movies` | `/data/medias/films` | `REMOVARR_RADARR_PATH_MAP=/movies=/data/medias/films` |
| `/volume3/chill/medias` | Jellyfin: `/media` | `/data/medias` | `REMOVARR_JELLYFIN_PATH_MAP=/media=/data/medias` |

- Find the path each app uses in its settings (qBittorrent: default save path; Sonarr and Radarr: root folders;
  Jellyfin: library folders), or in its own `volumes:` lines.
- Several folders for one app: separate the pairs with a comma.
- An app that already uses `/data/...` like removarr: write `/data=/data`.
- Removarr never guesses a mapping. A missing one shows up as many "unmapped" issues.

### 3. Create the config folder

It must belong to your `UID:GID`:

```sh
mkdir -p config
sudo chown 1026:100 config    # your UID:GID
```

### 4. Start

```sh
docker compose up -d
docker compose ps              # wait for "healthy"
docker compose logs removarr   # explains any setting it refuses
```

Open `http://127.0.0.1:8012`. Sign in as `admin` with your password.

**From another device** (for example the NAS from your PC), add to `.env`, then run `docker compose up -d` again:

```sh
WEB_BIND=0.0.0.0
REMOVARR_COOKIE_SECURE=false   # plain HTTP: only on a network you trust
```

Then open `http://<your server IP>:8012`. For access from outside your home, use a
[reverse proxy](#reverse-proxy) with HTTPS instead.

**Apps by name.** To write `http://sonarr:8989` instead of an IP, uncomment the `networks` lines at the end of
`docker-compose.yml` and put the name of your apps' Docker network.

## First dry run

1. On the **Dashboard**, start a scan. It takes seconds to minutes, depending on your disks.
2. Open **Issues**. Check each category against what you know. Many "unmapped" items mean a path mapping is missing.
3. Select a few issues and create a plan. Read the preview, approve it, then **simulate** it. Nothing is changed.
4. Check **History**, **Jobs** and **Logs**.

Repeat until the proposals look right.

## Going live

1. Back up `config` (see [Backup](#backup-and-rollback)).
2. In `.env`, set `REMOVARR_DRY_RUN=false`. Run `docker compose up -d`.
3. Start with one or two simple plans, such as turning a copy into a hardlink. Check the result in qBittorrent and
   Jellyfin.
4. Turn on more actions only when you need them: the `REMOVARR_CAP_*` flags in `.env`. ARR actions (manual import,
   queue removal, monitoring, grab) are off by default.
5. Automatic mode (`REMOVARR_AUTO_MODE=true`) is optional. It only runs plans that pass every rule: minimum age, ARR
   check, full comparison, complete scan. It stops at the first doubt.

## Other installs

### Saltbox

[`examples/saltbox/`](examples/saltbox/) holds an Ansible role (one command, through
[saltbox_mod](https://github.com/saltyorg/saltbox_mod)) and a Compose file. Both follow Saltbox conventions:
- the Saltbox user, never root;
- one `/mnt:/mnt` mount, so hardlinks work;
- `/opt/removarr` for the database;
- the `saltbox` network;
- Traefik and Authelia at `https://removarr.<your domain>`.

Removarr scans the real disk, `/mnt/local`, not the mergerfs union `/mnt/unionfs`. Hardlinks are native there, and no
cloud file is ever downloaded. The apps report `/mnt/unionfs` paths: the role maps them to `/mnt/local`.

| Folder | Default path |
|---|---|
| Completed downloads | `/mnt/local/downloads/torrents/qbittorrent/completed` |
| Incomplete downloads | `/mnt/local/downloads/torrents/qbittorrent/incoming` |
| Media | `/mnt/local/Media/Movies` and `/mnt/local/Media/TV` |

Every folder must exist.

**With the role (recommended on Saltbox):**

1. Install saltbox_mod and copy the role:
   ```sh
   sb install saltbox-mod
   git clone https://github.com/garnajee/removarr.git /tmp/removarr
   cp -r /tmp/removarr/examples/saltbox/roles/removarr /opt/saltbox_mod/roles/
   ```
2. In `/opt/saltbox_mod/saltbox_mod.yml`, add this line under `roles:`, between `# Apps Start` and `# Apps End`:
   ```yaml
       - { role: removarr, tags: ['removarr'] }
   ```
3. Create the secrets:
   ```sh
   docker run --rm -it ghcr.io/garnajee/removarr hash-password   # type the password
   openssl rand -hex 64                                           # session key
   ```
4. Run `sb edit inventory` and add your settings. Keep the single quotes. Each app is optional.
   ```yaml
   removarr_role_password_hash: '$argon2id$v=19$...'   # the full hash-password output
   removarr_role_session_key: '...'
   removarr_role_qbit_username: 'your qBittorrent user'
   removarr_role_qbit_password: '...'
   removarr_role_sonarr_api_key: '...'
   removarr_role_radarr_api_key: '...'
   removarr_role_jellyfin_api_key: '...'
   ```
5. Install: `sb install mod-removarr`. Run it again after any change, or to update.
6. Open `https://removarr.<your domain>`. Sign in through Authelia, then with removarr. Do a
   [first dry run](#first-dry-run). To go live, add this line to the inventory and redo step 5:
   ```yaml
   removarr_role_docker_envs_custom: { REMOVARR_DRY_RUN: 'false' }
   ```

Other overrides, in the same inventory:
- other folders or mappings: `removarr_role_media_roots`, `removarr_role_*_path_map`;
- no incomplete folder: `removarr_role_incomplete_root: ''`;
- a pinned version: `removarr_role_docker_image_tag: '0.1.8'`;
- no Authelia: `removarr_role_traefik_sso_middleware: ''`;
- any other variable: `removarr_role_docker_envs_custom`.

**With Compose on Saltbox:** copy [`examples/saltbox/compose.yaml`](examples/saltbox/compose.yaml) to
`/opt/removarr/compose.yaml`.
1. Set `user:`, `TZ` and your domain in it.
2. Create `/opt/removarr/.env` with `REMOVARR_PASSWORD_HASH`, `REMOVARR_SESSION_KEY` and your app URLs and keys.
3. Add `REMOVARR_TRUSTED_PROXIES` with the output of
   `docker network inspect saltbox -f '{{(index .IPAM.Config 0).Subnet}}'`.
4. Run `docker compose -f /opt/removarr/compose.yaml up -d`.

**Limits on Saltbox:**
- Media already uploaded to the cloud is not on `/mnt/local`. Removarr doesn't see it, so never touches it. The
  matching ARR files may show as missing.
- Check the case of the Radarr folder: `Movies` or `movies`. Paths are case-sensitive.
- Other qBittorrent save paths go in `REMOVARR_QBIT_EXTERNAL_PREFIXES`, through `removarr_role_docker_envs_custom`.

### Build the image yourself

```sh
git clone https://github.com/garnajee/removarr.git && cd removarr
docker build -t removarr:local .
```

Then replace the `image:` line of `docker-compose.yml` with `image: removarr:local`.

## Configuration

All settings are environment variables in `.env`. [`.env.example`](.env.example) lists them all, with their
defaults.

| Variable | Default | Purpose |
|---|---|---|
| `REMOVARR_DRY_RUN` | `true` | Change nothing |
| `REMOVARR_AUTO_MODE` | `false` | Run safe plans automatically |
| `REMOVARR_*_PATH_MAP` | none | Folder in the app = folder in removarr |
| `REMOVARR_EXPECTED_OWNER` | `UID:GID` | Identity checked for permission issues: what it cannot read or write |
| `REMOVARR_SCAN_INTERVAL_MINUTES` | `1440` | Full scan schedule (`0` = manual only) |
| `REMOVARR_QBIT_REFRESH_MINUTES` | `60` | qBittorrent refresh, without disk access (`0` = off) |
| `REMOVARR_USERNAME` | `admin` | Sign-in name |
| `REMOVARR_COOKIE_SECURE` | `true` | Session cookie over HTTPS only |
| `REMOVARR_TRUSTED_PROXIES` | empty | Reverse proxy addresses or networks |
| `REMOVARR_LOG_LEVEL` | `info` | `debug`, `info`, `warn`, `error` |
| `TZ` | `UTC` | Time zone of the times shown in the web UI (e.g. `Europe/Paris`) |

**Several media folders with no common parent** (for example `films/` and `series/` directly in `DATA_DIR`, next to
`completed/`): `MEDIA_DIR` takes one folder only. Edit the `REMOVARR_MEDIA_ROOTS` line of `docker-compose.yml`:
`REMOVARR_MEDIA_ROOTS: /data/films,/data/series`.

**Optional config file.** Non-secret settings can also go in `/config/removarr.toml` (or the path in
`REMOVARR_CONFIG_FILE`). See the commented example [`examples/removarr.toml`](examples/removarr.toml). Environment
variables win over the file. Secrets are only read from the environment. Unknown keys are refused.

## Reverse proxy

To reach removarr from the internet, put it behind a reverse proxy with HTTPS. Keep `REMOVARR_COOKIE_SECURE=true`.

- Set `REMOVARR_TRUSTED_PROXIES` to the proxy address or network, for example `172.18.0.0/16`. Without it, removarr
  ignores `X-Forwarded-For`, and every client shares one login rate limit. A few failed sign-ins from anyone could
  then block you for 15 minutes. The log event `forwarded_header_untrusted_peer` warns about it.
- With Docker port publishing, the peer may be the bridge gateway, not the proxy. Check `client_ip` in the `login_*`
  log lines, and trust that address.
- The proxy must keep the `Host` header (or send `X-Forwarded-Host`). Otherwise forms are refused.

## Operations

### Health

The image's healthcheck calls `/healthz` locally. It touches neither the disks nor the database, so it never wakes a
sleeping drive. `/readyz` also checks the database.

### Upgrade

```sh
docker compose stop removarr && cp -a config "config.backup-$(date +%Y%m%d)"
docker compose pull && docker compose up -d
docker compose logs -f removarr
```

In production, pin a version with `IMAGE_TAG=0.1.8` in `.env`. Database migrations run at startup.

### Backup and rollback

The database lives in `config` (`removarr.db` and its `-wal` and `-shm` files). Stop the container for a clean copy:

```sh
docker compose stop removarr
cp -a config "config.backup-$(date +%Y%m%d)"
docker compose start removarr
```

To roll back: stop the container, restore the backup, set the previous `IMAGE_TAG`, then `docker compose up -d`.
Never run an older version on a database migrated by a newer one. Back up `.env` separately: it holds your secrets.

### After a crash

At startup, removarr reads its journal. Torrents whose data did not change are resumed. Uncertain ones stay stopped,
and are listed for review. Temporary `.removarr-link-*` files may remain next to a file being consolidated. The
recovery note says which ones you can delete.

## Known limitations

- The settings, file explorer and media pages are not built yet. Settings are edited in `.env`.
- The manual ARR search page exists at `/media/{service}/{id}`, but no page links to it yet.
- Reports RPT-05, RPT-08 and RPT-09 of the specification are not produced.
- Numbers and dates are not localized. The interface is in English and French.
- The dashboard counter of torrents left stopped always shows 0.
- An interrupted job does not link to the job that replaced it.
- Leftover `.removarr-link-*` files are not cleaned up automatically.
- Tested against fakes of the qBittorrent, Sonarr, Radarr and Jellyfin APIs, and in the container. Start with a dry
  run on your own setup.

## Development

Needs Rust 1.91 or newer.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p removarr     # binary: target/release/removarr
```

Run locally with `removarr serve`. Set `REMOVARR_DATA_DIR` and the roots for a local run. Details and crate rules:
[`docs/development.md`](docs/development.md).

**Demo environment.** Try the interface on synthetic data, with fake qBittorrent, Sonarr, Radarr and Jellyfin. Nothing
real is touched:

```sh
docker compose -f examples/demo/compose.yaml up -d --build
```

Open `http://localhost:8012`, sign in as `admin` / `demo`, then click **Scan now**. After a code change, run the same
command again (cached rebuild). `docker compose -f examples/demo/compose.yaml down -v` resets the data and the database.

Optional checks:
- Performance budgets, after a release build:
  `cargo test -p removarr-e2e-perf --test perf_budgets -- --ignored --nocapture --test-threads=1`.
- Container smoke test: `crates/e2e-perf/scripts/container-smoke.sh` (needs Docker).

CI runs formatting, Clippy, tests, a release build, a dependency advisory check and an image build on every pull
request and push to `main`. Images (`linux/amd64`, `linux/arm64`, with SBOM and provenance) are published to GHCR
when a `v*.*.*` tag is pushed. `latest` only moves for non-prerelease versions.

| Path | Content |
|---|---|
| `crates/` | Rust workspace: `domain`, `config`, `storage`, `fs`, `qbit`, `arr`, `jellyfin`, `matching`, `workflows`, `jobs`, `reporting`, `web`, `app` (the `removarr` binary), test crates |
| `locales/` | English and French interface text |
| `examples/` | Commented config file, Saltbox role and Compose file |
| `docs/` | Architecture, release assessment, security reports |
| `.claude/agents/` | The agents that built the application |

## License

[GNU Affero General Public License v3.0 or later](LICENSE) (AGPL-3.0-or-later).

You may use, modify, fork and sell this software. If you distribute it, or offer a modified version over a network
(for example as a hosted service), you must publish its full source code under the same license.
