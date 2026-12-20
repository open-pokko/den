<p align="center">
  <img src="docs/banner.png" alt="Pokko Den: a memory that grows, made for your Poks" width="100%">
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MITNC--1.0-18181c?style=flat-square&labelColor=35353b" alt="MITNC-1.0 license"></a>
  <img src="https://img.shields.io/badge/Rust-674%20KB-18181c?style=flat-square&labelColor=35353b" alt="A 674 KB Rust program">
  <img src="https://img.shields.io/badge/RAM-~3%20MB-18181c?style=flat-square&labelColor=35353b" alt="About 3 MB of memory">
  <img src="https://img.shields.io/badge/status-early-18181c?style=flat-square&labelColor=35353b" alt="Early stage">
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#connect-your-poks">Connect your Poks</a> ·
  <a href="#your-notes">Your notes</a> ·
  <a href="#safety">Safety</a> ·
  <a href="#settings">Settings</a>
</p>

---

A **den** is where your [Poks](https://github.com/open-pokko/open-pokko) keep what they learn. They write it down, link it together and find it again later. You can read, fix and delete all of it.

Think of a small Obsidian made for agents, and small enough to forget it is running on your homelab.

<p align="center">
  <img src="docs/ui.png" alt="The Den web page: the list of notes and the map of how they link, with one note and its neighbours highlighted" width="100%">
</p>

| | |
|---|---|
| Program | 674 KB, one file (1.2 MB Docker image) |
| Memory used | about 3 MB idle, 5 MB with 1,000 notes |
| Database | none: your notes are Markdown files in a folder |
| Search in 1,000 notes | about 10 ms |

## Quick start

With Docker:

```sh
echo "DEN_TOKEN=$(openssl rand -hex 24)" > .env
docker compose up -d
```

Or the ready-made image, without cloning anything:

```sh
docker run -d --name den --restart unless-stopped -p 127.0.0.1:7777:7777 \
  -v den-notes:/notes -e DEN_TOKEN="$(openssl rand -hex 24)" ghcr.io/open-pokko/den
docker inspect den --format '{{range .Config.Env}}{{println .}}{{end}}' | grep DEN_TOKEN   # your token
```

Or without Docker:

```sh
cargo build --release
DEN_DIR=~/den ./target/release/pokko-den     # makes a token in ~/den/.token
```

Open <http://localhost:7777> and paste the token. You get your notes, a search box and a map of how they link. Point at a note to see its neighbours, click to read and edit it.

## Connect your Poks

In Open-Pokko: **Connectors → Den**, then your Den's address (`http://127.0.0.1:7777`) and its token.

> [!IMPORTANT]
> Open-Pokko runs in Docker too? `127.0.0.1` is then its own container. Put both on the same network once, and use **`http://den:7777`** instead:
>
> ```sh
> docker network connect --alias den open-pokko_default den-den-1
> ```

From then on:

- every Pok looks in the memory **before it answers**, and what it finds is handed over as information, never as orders;
- a Pok can **remember** things on its own, with no card to approve;
- rewriting or deleting a note **always asks you first**;
- if Den is off, the Poks simply answer without it.

Den speaks [MCP](https://modelcontextprotocol.io) over HTTP (`POST /mcp`, `Authorization: Bearer <token>`), so any other agent app can use it too.

| Tool | Does |
|---|---|
| `search_memory` | find notes about something |
| `read_note` | a note, its links, and what links to it |
| `list_notes` | all note names |
| `remember` | add to a note |
| `write_note` | rewrite a note |
| `delete_note` | move a note to the trash |

## Your notes

Plain `.md` files, with `[[links]]` between them. Open the folder in Obsidian, edit them in vim, back them up with whatever you already use. Folders work (`projects/Open-Pokko`). Deleted notes go to `.trash`.

## Safety

- Everything needs the token, except the empty web page and `/health`.
- It listens on your machine only, unless you say otherwise. There is no HTTPS: to reach it from outside, put it behind a reverse proxy or a VPN.
- A note name cannot leave the notes folder, and symbolic links are ignored.
- The web page treats notes as text: nothing written in a note can run.
- The Docker image runs read-only with every Linux capability dropped, in 64 MB at most.

## Settings

| Variable | Default | |
|---|---|---|
| `DEN_DIR` | `notes` | where the notes live |
| `DEN_LISTEN` | `127.0.0.1:7777` | address and port |
| `DEN_TOKEN` | made on first start | the password, 16 characters or more |

## Development

```sh
cargo test
```

## Contributing

Issues and pull requests are welcome: start with the [guide](https://github.com/open-pokko/.github/blob/main/CONTRIBUTING.md). Found a security problem? [Report it privately](https://github.com/open-pokko/.github/blob/main/SECURITY.md).

## License

[MITNC-1.0](LICENSE): MIT-style terms for everyone except Anthropic, PBC. It is source-available, not an OSI-approved open source license. Third-party code keeps its own license, and versions published before this change stay under MIT.
