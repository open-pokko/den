//! The notes: Markdown files in one folder. The files are the only truth, there is no database.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const MAX_NOTE: usize = 256 * 1024;
const MAX_NOTES: usize = 20_000;
const MAX_DEPTH: usize = 4;

pub struct Vault {
    root: PathBuf,
}

pub struct Note {
    pub name: String,
    pub text: String,
    /// Seconds since 1970.
    pub changed: u64,
}

pub struct Hit {
    pub name: String,
    pub excerpt: String,
    score: usize,
}

/// A note name is a relative path without ".md": "Sam", "projects/Open-Pokko".
pub fn clean_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    let name = name.strip_suffix(".md").unwrap_or(name);
    let parts: Vec<&str> = name.split('/').map(str::trim).collect();
    let bad = |part: &&str| part.is_empty() || part.starts_with('.') || part.len() > 120 || part.chars().any(|c| c.is_control() || "\\:*?\"<>|[]#".contains(c));
    if parts.len() > MAX_DEPTH || parts.iter().any(bad) {
        return Err(format!("\"{name}\" is not a valid note name"));
    }
    Ok(parts.join("/"))
}

/// Lower case without accents, so that "ecole" finds "École".
fn fold(text: &str) -> String {
    text.chars()
        // A file made on a Mac often writes "é" as "e" followed by its accent.
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        })
        .collect()
}

/// The targets of every [[link]], [[link|label]] or [[link#part]].
pub fn links(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("[[") {
        rest = &rest[start + 2..];
        let Some(end) = rest.find("]]") else { break };
        let target = rest[..end].split(['|', '#']).next().unwrap_or("").trim();
        if !target.is_empty() && !target.contains(['\n', '[']) && !found.iter().any(|f| f == target) {
            found.push(target.to_string());
        }
        rest = &rest[end + 2..];
    }
    found
}

/// Every note by the ways a link can write it, prepared once: a big den has thousands of links to follow.
pub struct Names<'a> {
    full: HashMap<String, &'a String>,
    end: HashMap<String, &'a String>,
}

impl<'a> Names<'a> {
    pub fn new(notes: &'a BTreeMap<String, Note>) -> Self {
        let mut names = Self { full: HashMap::new(), end: HashMap::new() };
        for name in notes.keys() {
            let folded = fold(name);
            names.end.entry(folded.rsplit('/').next().unwrap_or("").to_string()).or_insert(name);
            names.full.entry(folded).or_insert(name);
        }
        names
    }

    /// A link points to a note by its full name or just its last part, whatever the case.
    pub fn find(&self, link: &str) -> Option<&'a String> {
        let wanted = fold(link);
        self.full.get(&wanted).or_else(|| self.end.get(&wanted)).copied()
    }
}

impl Vault {
    pub fn open(root: &Path) -> Result<Self, String> {
        fs::create_dir_all(root).map_err(|e| format!("cannot create {}: {e}", root.display()))?;
        Ok(Self { root: root.to_path_buf() })
    }

    /// Where a note lives, for a name from `clean_name` or from the folder itself.
    /// Refuses to go through a symbolic link: it could lead anywhere.
    fn path(&self, name: &str) -> Result<PathBuf, String> {
        let mut path = self.root.clone();
        let parts: Vec<&str> = name.split('/').collect();
        for (i, part) in parts.iter().enumerate() {
            path.push(if i + 1 == parts.len() { format!("{part}.md") } else { part.to_string() });
            if fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err("that note is a symbolic link".into());
            }
        }
        Ok(path)
    }

    /// The note to change, found the way read() finds it: this file, or a note a link would lead to, or a new one.
    fn target(&self, name: &str) -> Result<String, String> {
        let exact = clean_name(name);
        if let Ok(exact) = &exact {
            if self.path(exact)?.exists() {
                return Ok(exact.clone());
            }
        }
        let wanted = exact.as_deref().unwrap_or(name.trim());
        // A name Den would not choose itself ("Why?") is fine when the file is already there.
        Names::new(&self.all()).find(wanted).cloned().map_or(exact, Ok)
    }

    /// Every note, by name.
    pub fn all(&self) -> BTreeMap<String, Note> {
        let mut notes = BTreeMap::new();
        self.walk(&self.root, "", 1, &mut notes);
        notes
    }

    fn walk(&self, dir: &Path, prefix: &str, depth: usize, notes: &mut BTreeMap<String, Note>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            // file_type() does not follow links, so a linked folder is neither.
            let Ok(kind) = entry.file_type() else { continue };
            if file.starts_with('.') || notes.len() >= MAX_NOTES {
                continue;
            }
            if kind.is_dir() && depth < MAX_DEPTH {
                self.walk(&entry.path(), &format!("{prefix}{file}/"), depth + 1, notes);
            } else if kind.is_file() {
                let Some(stem) = file.strip_suffix(".md") else { continue };
                let Ok(meta) = entry.metadata() else { continue };
                if meta.len() > MAX_NOTE as u64 {
                    continue;
                }
                let Ok(text) = fs::read_to_string(entry.path()) else { continue };
                let changed = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                let name = format!("{prefix}{stem}");
                notes.insert(name.clone(), Note { name, text, changed });
            }
        }
    }

    /// The note itself, found like a link would find it.
    pub fn read(&self, name: &str) -> Result<(Note, Vec<String>), String> {
        let mut notes = self.all();
        let names = Names::new(&notes);
        let name = name.trim();
        let found = names.find(name.strip_suffix(".md").unwrap_or(name)).cloned().ok_or_else(|| format!("no note called \"{name}\""))?;
        let backlinks = notes
            .values()
            .filter(|n| n.name != found && links(&n.text).iter().any(|l| names.find(l) == Some(&found)))
            .map(|n| n.name.clone())
            .collect();
        Ok((notes.remove(&found).expect("just found"), backlinks))
    }

    pub fn write(&self, name: &str, text: &str) -> Result<String, String> {
        if text.len() > MAX_NOTE {
            return Err("the note is too long: split it into several linked notes".into());
        }
        let name = self.target(name)?;
        let path = self.path(&name)?;
        // A file it cannot read looks like a missing note: writing would erase everything in it.
        if path.is_file() && (fs::metadata(&path).map_or(0, |m| m.len()) > MAX_NOTE as u64 || fs::read_to_string(&path).is_err()) {
            return Err(format!("the file \"{name}.md\" exists but cannot be read (over 256 KB, or not UTF-8): nothing was changed"));
        }
        fs::create_dir_all(path.parent().expect("inside the vault")).map_err(|e| e.to_string())?;
        // Written aside then renamed: a power cut never leaves half a note.
        let draft = path.with_extension("md.tmp");
        let mut file = fs::File::create(&draft).map_err(|e| e.to_string())?;
        file.write_all(text.as_bytes()).and_then(|_| file.sync_all()).map_err(|e| e.to_string())?;
        fs::rename(&draft, &path).map_err(|e| e.to_string())?;
        Ok(name)
    }

    pub fn append(&self, name: &str, addition: &str) -> Result<String, String> {
        let target = self.target(name)?;
        // A file it cannot read counts as empty here: write() then refuses to touch it.
        let mut text = fs::read_to_string(self.path(&target)?).unwrap_or_default();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(addition.trim_end());
        text.push('\n');
        self.write(&target, &text)
    }

    /// Deleted notes go to .trash, nothing is lost for good.
    pub fn delete(&self, name: &str) -> Result<(), String> {
        let name = self.target(name)?;
        let path = self.path(&name)?;
        if !path.is_file() {
            return Err(format!("no note called \"{name}\""));
        }
        let trash = self.root.join(".trash");
        fs::create_dir_all(&trash).map_err(|e| e.to_string())?;
        let stamp = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
        fs::rename(&path, trash.join(format!("{stamp}-{}.md", name.replace('/', "-")))).map_err(|e| e.to_string())
    }

    /// Notes containing the words, best first. A word in the title counts much more.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        // "Sam?" or (Sam) looks for Sam, but "C++" keeps its signs.
        let bare = |word: &str| {
            let letters = word.trim_matches(|c: char| !c.is_alphanumeric());
            if letters.chars().count() > 1 { letters } else { word }.to_string()
        };
        let words: Vec<String> = fold(query).split_whitespace().map(bare).filter(|w| w.chars().count() > 1).collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<Hit> = self
            .all()
            .into_values()
            .filter_map(|note| {
                let title = fold(&note.name);
                let body = fold(&note.text);
                let mut score = 0;
                for word in &words {
                    let in_title = title.contains(word.as_str());
                    let count = body.matches(word.as_str()).count();
                    // Matching one more word beats repeating the same one.
                    if in_title || count > 0 {
                        score += 100 + if in_title { 50 } else { 0 } + count.min(20);
                    }
                }
                let line = note.text.lines().find(|l| words.iter().any(|w| fold(l).contains(w.as_str()))).or_else(|| note.text.lines().find(|l| !l.trim().is_empty()));
                let excerpt = line.unwrap_or("").trim().chars().take(200).collect();
                (score > 0).then_some(Hit { name: note.name, excerpt, score })
            })
            .collect();
        hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name)));
        hits.truncate(limit);
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(name: &str) -> Vault {
        let dir = std::env::temp_dir().join(format!("den-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Vault::open(&dir).unwrap()
    }

    #[test]
    fn names_cannot_leave_the_folder() {
        for bad in ["../secret", "/etc/passwd", "a/../../b", ".token", "a//b", "", "a/.hidden", "x\\y", "a/b/c/d/e"] {
            assert!(clean_name(bad).is_err(), "{bad} should be refused");
        }
        assert_eq!(clean_name("projects/Open-Pokko.md").unwrap(), "projects/Open-Pokko");
        assert_eq!(clean_name("L'école d'été").unwrap(), "L'école d'été");
    }

    #[test]
    fn symbolic_links_are_not_followed() {
        let v = vault("symlink");
        let outside = std::env::temp_dir().join(format!("den-outside-{}", std::process::id()));
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.md"), "secret").unwrap();
        std::os::unix::fs::symlink(&outside, v.root.join("door")).unwrap();
        std::os::unix::fs::symlink(outside.join("secret.md"), v.root.join("window.md")).unwrap();
        assert!(v.all().is_empty());
        assert!(v.read("door/secret").is_err());
        assert!(v.write("door/new", "x").is_err());
        assert!(v.write("window", "x").is_err());
        assert_eq!(fs::read_to_string(outside.join("secret.md")).unwrap(), "secret");
    }

    #[test]
    fn links_find_their_notes() {
        assert_eq!(links("[[Sam]] et [[projects/Pokko|le projet]], [[Sam#goûts]] [[ ]]"), ["Sam", "projects/Pokko"]);
        let v = vault("links");
        v.write("people/Sam", "Aime le café. Travaille sur [[pokko]].").unwrap();
        v.write("projects/Pokko", "Le projet de [[Sam]].").unwrap();
        let (note, backlinks) = v.read("pokko").unwrap();
        assert_eq!(note.name, "projects/Pokko");
        assert_eq!(backlinks, ["people/Sam"]);
    }

    #[test]
    fn a_big_den_is_read_quickly() {
        let v = vault("big");
        for i in 0..4000 {
            let text: String = (1..=8).map(|k| format!("[[Note {}]] ", (i * 7 + k) % 4000)).collect();
            fs::write(v.root.join(format!("Note {i}.md")), text).unwrap();
        }
        let started = std::time::Instant::now();
        assert_eq!(v.read("note 8").unwrap().1.len(), 8);
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    }

    #[test]
    fn search_ignores_accents_and_ranks_titles_first() {
        let v = vault("search");
        v.write("École", "Epitech.").unwrap();
        v.write("Journal", "Aujourd'hui à l'ecole.").unwrap();
        v.write("Cuisine", "Des pâtes.").unwrap();
        let names: Vec<String> = v.search("ecole", 10).into_iter().map(|h| h.name).collect();
        assert_eq!(names, ["École", "Journal"]);
        assert!(v.search("  ", 10).is_empty());
    }

    #[test]
    fn search_ignores_the_punctuation_around_a_word() {
        let v = vault("punctuation");
        v.write("Sam", "Aime le café et C++.").unwrap();
        for query in ["\"Sam\"", "Qui est Sam ?", "Sam?", "(café)", "C++"] {
            assert_eq!(v.search(query, 10).len(), 1, "{query}");
        }
    }

    #[test]
    fn accents_written_in_two_characters_are_the_same_accents() {
        let v = vault("mac");
        fs::write(v.root.join("E\u{301}cole.md"), "De\u{301}but le 4.").unwrap();
        assert_eq!(v.read("École").unwrap().0.text, "De\u{301}but le 4.");
        assert_eq!(v.search("début", 10).len(), 1);
        v.append("École", "Fin le 9.").unwrap();
        assert_eq!(v.all().len(), 1);
    }

    #[test]
    fn appending_and_deleting() {
        let v = vault("append");
        v.append("Sam", "- aime le café").unwrap();
        v.append("sam", "- déteste les lundis").unwrap();
        assert_eq!(v.read("Sam").unwrap().0.text, "- aime le café\n- déteste les lundis\n");
        v.delete("Sam").unwrap();
        assert!(v.read("Sam").is_err());
        assert_eq!(fs::read_dir(v.root.join(".trash")).unwrap().count(), 1);
    }

    #[test]
    fn adding_to_a_note_keeps_what_it_said_however_it_is_named() {
        let v = vault("names");
        v.append("projects/Pokko", "first").unwrap();
        for name in ["projects/Pokko.md", "projects / Pokko", "pokko.md", " POKKO "] {
            assert_eq!(v.append(name, "more").unwrap(), "projects/Pokko", "{name}");
        }
        assert_eq!(v.read("projects/Pokko").unwrap().0.text, "first\nmore\nmore\nmore\nmore\n");
        assert_eq!(v.all().len(), 1);
    }

    #[test]
    fn a_note_is_rewritten_and_deleted_by_the_names_it_is_read_by() {
        let v = vault("short");
        v.write("projects/Pokko", "old").unwrap();
        fs::write(v.root.join("Why?.md"), "made by hand").unwrap();
        for (name, full) in [("pokko", "projects/Pokko"), ("Pokko.md", "projects/Pokko"), ("why?", "Why?")] {
            assert_eq!(v.read(name).unwrap().0.name, full);
            assert_eq!(v.write(name, "new").unwrap(), full);
            assert_eq!(v.read(full).unwrap().0.text, "new");
        }
        assert_eq!(v.all().len(), 2);
        // The exact name always wins.
        assert_eq!(v.write("archive/Pokko", "other").unwrap(), "archive/Pokko");
        v.delete("projects/Pokko").unwrap();
        v.delete("pokko").unwrap();
        v.delete("Why?").unwrap();
        assert!(v.all().is_empty());
        assert!(v.delete("pokko").is_err());
        assert!(v.write("../Why?", "x").is_err());
    }

    #[test]
    fn a_note_it_cannot_read_is_never_overwritten() {
        let v = vault("unreadable");
        let long = "x".repeat(MAX_NOTE + 1);
        fs::write(v.root.join("Journal.md"), &long).unwrap();
        fs::write(v.root.join("Old.md"), b"caf\xe9").unwrap();
        for name in ["Journal", "Old"] {
            assert!(v.append(name, "- new line").is_err(), "{name}");
            assert!(v.write(name, "new text").is_err(), "{name}");
        }
        assert_eq!(fs::read_to_string(v.root.join("Journal.md")).unwrap(), long);
        assert_eq!(fs::read(v.root.join("Old.md")).unwrap(), b"caf\xe9");
    }
}
