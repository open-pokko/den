# Pokko Den

**A memory for your [Poks](https://github.com/open-pokko/open-pokko).** They write down what they learn, link it together, and find it again later. You can read, fix and delete all of it.

Like a small Obsidian made for agents, small enough to forget it is running on your homelab:

| | |
|---|---|
| Program | 634 KB, one file (1.2 MB Docker image) |
| Memory used | about 3 MB idle, 5 MB with 1,000 notes |
| Database | none: your notes are Markdown files in a folder |
| Search in 1,000 notes | about 10 ms |

## Run it

With Docker:

```sh
echo "DEN_TOKEN=$(openssl rand -hex 24)" > .env
docker compose up -d
```

Or without:

```sh
cargo build --release
DEN_DIR=~/den ./target/release/pokko-den     # makes a token in ~/den/.token
```

Open <http://localhost:7777> and paste the token. You get your notes, a search box and a map of how they link.

## Connect your Poks

In Open-Pokko: **Connecteurs → add your own server**

| Field | Value |
|---|---|
| Name | `Den` |
| Address | `http://127.0.0.1:7777/mcp` |
| Header | `Authorization: Bearer <your token>` |

Reading is allowed straight away. Writing asks you first; set `remember` to « Libre » to let the memory grow on its own.

Den speaks [MCP](https://modelcontextprotocol.io) over HTTP, so other agent apps can use it too.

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

## Settings

| Variable | Default | |
|---|---|---|
| `DEN_DIR` | `notes` | where the notes live |
| `DEN_LISTEN` | `127.0.0.1:7777` | address and port |
| `DEN_TOKEN` | made on first start | the password, 16 characters or more |

MIT license.
