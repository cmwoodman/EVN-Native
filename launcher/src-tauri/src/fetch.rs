//! Downloads: EV Nova Community Edition and the TCs, from the list in mirror.json (docs/PLAN.md, *The
//! launcher*): each file's addresses in the order to try (escape-velocity.games first, then our
//! mirror on files.evedit.net), its size and checksums, checked whichever address answers. The list the
//! launcher ships with says which files those are; the one on evedit.net can only add addresses.

use crate::setup::{hex, identify, normalize_game_folder, release_zips, Env, GameBuild, Offer, NO_EXE};
use md5::Md5;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Where EV Nova Community Edition comes from, for the player to read about it or get it themselves.
pub const SOURCE_PAGE: &str = "https://escape-velocity.games/";

const LIST_URLS: &[&str] = &["https://evedit.net/archive/mirror.json", "https://files.evedit.net/mirror/mirror.json"];

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MirrorFile {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// the game's release ("r4"); empty for a TC
    #[serde(default)]
    pub version: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
    /// shown beside the SHA-256, for a player checking a download of their own
    #[serde(default)]
    pub md5: String,
    /// the date the original site gives the file (its Last-Modified), to see whether it still has it
    #[serde(default)]
    pub modified: String,
    pub urls: Vec<String>,
}

impl MirrorFile {
    pub fn offer(&self) -> Offer {
        Offer { name: self.name.clone(), url: self.urls.first().cloned().unwrap_or_default(), size: self.size, sha256: self.sha256.clone(), md5: self.md5.clone() }
    }
}

/// A file as it came: where from, and its checksums, worked out from its own bytes.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Got {
    /// the address it came from; empty for a file the player had
    #[serde(default)]
    pub from: String,
    pub file: String,
    pub sha256: String,
    pub md5: String,
    /// it's a file the launcher knows (the list's, or a release's own zip): both checksums are the same
    #[serde(default)]
    pub listed: bool,
    /// who published that SHA-256 ("GitHub"); empty when it was taken here
    #[serde(default)]
    pub sha256_by: String,
}

/// The checksums of a zip the player has, and whether it's a release's own (meta/builds.json, in the
/// launcher's engine folder).
pub fn check(path: &Path, engine: &Path) -> Result<Got, String> {
    let bad = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut f = fs::File::open(path).map_err(bad)?;
    let (mut sha, mut md5) = (Sha256::new(), Md5::new());
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).map_err(bad)?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
        md5.update(&buf[..n]);
    }
    let mut g = Got { file: path.file_name().unwrap_or_default().to_string_lossy().into_owned(), sha256: hex(&sha.finalize()), md5: hex(&md5.finalize()), ..Got::default() };
    if let Some(z) = release_zips(engine).into_iter().find(|z| z.sha256 == g.sha256 && z.md5 == g.md5) {
        g.listed = true;
        g.sha256_by = z.sha256_by;
    }
    Ok(g)
}

/// Whether the original site has the listed file now, going by the size and date it gives (it
/// publishes no checksum, and only the whole file shows its own): "same", "different", or "unknown"
/// when it can't be reached or doesn't say.
pub fn on_site(f: &MirrorFile) -> &'static str {
    let Some(url) = f.urls.first() else { return "unknown" };
    let Ok(r) = ureq::head(url).timeout(std::time::Duration::from_secs(10)).call() else { return "unknown" };
    same_file(f, r.header("Content-Length"), r.header("Last-Modified"))
}

fn same_file(f: &MirrorFile, size: Option<&str>, modified: Option<&str>) -> &'static str {
    let Some(size) = size.and_then(|s| s.trim().parse::<u64>().ok()) else { return "unknown" };
    if size != f.size {
        return "different";
    }
    match modified {
        Some(m) if !f.modified.is_empty() => if m.trim() == f.modified { "same" } else { "different" },
        _ => "unknown",
    }
}

fn read_list(p: &Path) -> Option<Vec<MirrorFile>> {
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(p).ok()?).ok()?;
    serde_json::from_value(v["files"].clone()).ok()
}

/// Where the launcher takes the game and the TCs from: the original site, and our mirror of it.
const HOSTS: &[&str] = &["https://download.escape-velocity.games/", "https://files.evedit.net/"];

/// The files the launcher may download: those of the list it shipped with, known by the checksums in
/// it. The list on evedit.net can only add addresses for the same bytes, on the same sites: it can't
/// bring in another file, or say what a file's checksum should be. A new file takes a new launcher.
pub fn list(app: &dyn Env, shipped: &Path) -> Vec<MirrorFile> {
    let mut ours = read_list(shipped).unwrap_or_default();
    let online = app.data_dir().ok().and_then(|d| read_list(&d.join("mirror.json"))).unwrap_or_default();
    for f in &mut ours {
        for url in online.iter().filter(|o| o.sha256 == f.sha256).flat_map(|o| &o.urls) {
            if HOSTS.iter().any(|h| url.starts_with(h)) && !f.urls.contains(url) {
                f.urls.push(url.clone());
            }
        }
    }
    ours
}

/// Fetches the list again, for its addresses, when the player has asked for a download (the saved or
/// shipped one stays when both addresses fail).
pub fn refresh(app: &dyn Env) {
    for url in LIST_URLS {
        let Ok(resp) = ureq::get(url).timeout(std::time::Duration::from_secs(10)).call() else { continue };
        let Ok(text) = resp.into_string() else { continue };
        let ok = serde_json::from_str::<serde_json::Value>(&text).ok().is_some_and(|v| v["format"] == 1 && v["files"].is_array());
        if ok {
            if let Ok(d) = app.data_dir() {
                let _ = fs::create_dir_all(&d);
                let _ = fs::write(d.join("mirror.json"), text);
            }
            return;
        }
    }
}

/// Downloads one file of the list into dest (a file path), trying each address in turn; the bytes are
/// kept only when their size, SHA-256 and MD5 match. Answers where they came from.
pub fn download(app: &dyn Env, cancel: &AtomicBool, f: &MirrorFile, dest: &Path, step: &str) -> Result<Got, String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let part = dest.with_extension("part");
    let mut last_err = String::from("no address to download it from");
    for url in &f.urls {
        app.log(&format!("> {url}"));
        let resp = match ureq::get(url).call() {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("{url}: {e}");
                app.log(&last_err);
                continue;
            }
        };
        let mut reader = resp.into_reader();
        let mut out = fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
        let (mut h, mut m) = (Sha256::new(), Md5::new());
        let mut got: u64 = 0;
        let mut buf = vec![0u8; 1 << 16];
        let mut shown = std::time::Instant::now();
        let result: Result<(), String> = loop {
            if cancel.load(Ordering::Relaxed) {
                break Err("Canceled.".into());
            }
            let n = match reader.read(&mut buf) {
                Ok(n) => n,
                Err(e) => break Err(format!("{url}: {e}")),
            };
            if n == 0 {
                break Ok(());
            }
            h.update(&buf[..n]);
            m.update(&buf[..n]);
            if let Err(e) = out.write_all(&buf[..n]) {
                break Err(format!("{}: {e}", part.display()));
            }
            got += n as u64;
            if got > f.size {
                break Err(format!("{url}: bigger than the {} bytes it should be", f.size));
            }
            if shown.elapsed().as_millis() >= 100 {
                shown = std::time::Instant::now();
                let frac = if f.size > 0 { got as f64 / f.size as f64 } else { 0.0 };
                app.progress(0.95 * frac, format!("{step} {} of {} MB", got >> 20, f.size >> 20));
            }
        };
        drop(out);
        if let Err(e) = result {
            let _ = fs::remove_file(&part);
            if e == "Canceled." {
                return Err(e);
            }
            last_err = e;
            app.log(&last_err);
            continue;
        }
        let (sha, md5) = (hex(&h.finalize()), hex(&m.finalize()));
        if got != f.size || sha != f.sha256 || (!f.md5.is_empty() && md5 != f.md5) {
            let _ = fs::remove_file(&part);
            last_err = format!("{url}: not the expected file ({got} bytes, SHA-256 {sha}, MD5 {md5})");
            app.log(&last_err);
            continue;
        }
        fs::rename(&part, dest).map_err(|e| e.to_string())?;
        app.log(&format!("SHA-256 {sha}, MD5 {md5}: as listed"));
        return Ok(Got { from: url.clone(), file: f.file.clone(), sha256: sha, md5, listed: true, sha256_by: String::new() });
    }
    Err(format!("Couldn't download {}: {last_err}", f.name))
}

/// Unpacks a zip into a new folder (replacing it), skipping the Mac's own extras (__MACOSX, ._ files).
pub fn unzip(zipfile: &Path, into: &Path) -> Result<(), String> {
    let f = fs::File::open(zipfile).map_err(|e| format!("{}: {e}", zipfile.display()))?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("{}: {e}", zipfile.display()))?;
    let _ = fs::remove_dir_all(into);
    fs::create_dir_all(into).map_err(|e| e.to_string())?;
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = e.enclosed_name() else { continue };
        if rel.components().any(|c| {
            let s = c.as_os_str().to_string_lossy();
            s == "__MACOSX" || s.starts_with("._") || s == ".DS_Store"
        }) {
            continue;
        }
        let to: PathBuf = into.join(rel);
        if e.is_dir() {
            fs::create_dir_all(&to).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(p) = to.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let mut out = fs::File::create(&to).map_err(|e| format!("{}: {e}", to.display()))?;
        std::io::copy(&mut e, &mut out).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    Ok(())
}

/// The game out of a zip: Community Edition's as downloaded, by the launcher or by the player. It's
/// unpacked beside the game folder and its EV Nova.exe identified first, so a zip of something else
/// leaves the game that's there alone. Answers the game's folder and which build it is.
pub fn take_game(app: &dyn Env, zipfile: &Path) -> Result<(PathBuf, GameBuild), String> {
    let data = app.data_dir()?;
    let (new, into) = (data.join("game.new"), data.join("game"));
    let found = unzip(zipfile, &new).and_then(|_| {
        let dir = normalize_game_folder(&new).ok_or(NO_EXE)?;
        identify(&app.engine_dir(), &dir)
    });
    let build = match found {
        Ok(b) => b,
        Err(e) => {
            let _ = fs::remove_dir_all(&new);
            return Err(e);
        }
    };
    let _ = fs::remove_dir_all(&into);
    fs::rename(&new, &into).map_err(|e| format!("{}: {e}", into.display()))?;
    let dir = normalize_game_folder(&into).ok_or(NO_EXE)?;
    Ok((dir, build))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Here(PathBuf);
    impl Env for Here {
        fn data_dir(&self) -> Result<PathBuf, String> {
            Ok(self.0.clone())
        }
        fn engine_dir(&self) -> PathBuf {
            crate::setup::repo_engine()
        }
        fn progress(&self, _: f64, _: String) {}
        fn log(&self, _: &str) {}
    }

    /// A new, empty data folder for one test.
    fn here(name: &str) -> Here {
        let d = std::env::temp_dir().join(format!("ev-nova-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Here(d)
    }

    fn shipped() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../mirror.json")
    }

    fn zip_with(path: &Path, name: &str, bytes: &[u8]) {
        let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
        z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(bytes).unwrap();
        z.finish().unwrap();
    }

    #[test]
    fn the_shipped_list_cites_the_game() {
        let app = here("cites");
        let files = list(&app, &shipped());
        let g = files.iter().find(|f| f.kind == "game").unwrap();
        assert!(g.urls[0].starts_with("https://download.escape-velocity.games/"), "{}", g.urls[0]);
        assert_eq!(g.version, "r4");
        for f in &files {
            assert_eq!((f.sha256.len(), f.md5.len()), (64, 32), "{}", f.name);
        }
        let _ = fs::remove_dir_all(&app.0);
    }

    /// What evedit.net's list may do: add an address, on the sites we use, for a file the launcher
    /// already knows. Not a new checksum, not another site, not a file of its own.
    #[test]
    fn the_online_list_cant_change_what_is_downloaded() {
        let app = here("online");
        let ours = list(&app, &shipped());
        let mut on: serde_json::Value = serde_json::from_str(&fs::read_to_string(shipped()).unwrap()).unwrap();
        on["files"][0]["md5"] = serde_json::json!("0".repeat(32));
        on["files"][0]["urls"] = serde_json::json!([
            "https://example.com/EV_Nova_Community_Edition.zip",
            "http://files.evedit.net/a.zip",
            "https://files.evedit.net.example.com/a.zip",
            "https://files.evedit.net/moved/a.zip",
        ]);
        on["files"][1]["sha256"] = serde_json::json!("0".repeat(64));
        on["files"][1]["urls"] = serde_json::json!(["https://files.evedit.net/other.zip"]);
        let mut extra = on["files"][1].clone();
        extra["id"] = serde_json::json!("something-new");
        on["files"].as_array_mut().unwrap().push(extra);
        fs::write(app.0.join("mirror.json"), on.to_string()).unwrap();
        let got = list(&app, &shipped());
        assert_eq!(got.len(), ours.len());
        for (g, o) in got.iter().zip(&ours) {
            assert_eq!((&g.id, &g.sha256, &g.md5, g.size), (&o.id, &o.sha256, &o.md5, o.size));
        }
        let mut urls = ours[0].urls.clone();
        urls.push("https://files.evedit.net/moved/a.zip".into());
        assert_eq!(got[0].urls, urls);
        assert_eq!(got[1].urls, ours[1].urls);
        let _ = fs::remove_dir_all(&app.0);
    }

    #[test]
    fn a_zip_of_something_else_leaves_the_game() {
        let app = here("other");
        fs::create_dir_all(app.0.join("game/EV Nova")).unwrap();
        fs::write(app.0.join("game/EV Nova/EV Nova.exe"), b"the game").unwrap();
        let z = app.0.join("some.zip");
        zip_with(&z, "EV Nova/EV Nova.exe", b"another release");
        let said = take_game(&app, &z).unwrap_err();
        assert!(said.contains("r4") && said.contains("r5"), "{said}");
        zip_with(&z, "WineNova.app/readme.txt", b"the Mac version");
        assert!(take_game(&app, &z).unwrap_err().contains("Windows"));
        assert_eq!(fs::read(app.0.join("game/EV Nova/EV Nova.exe")).unwrap(), b"the game");
        assert!(!app.0.join("game.new").exists());
        let _ = fs::remove_dir_all(&app.0);
    }

    /// Every build has its release's zip, and the one the launcher downloads is one of them, the same
    /// in both places.
    #[test]
    fn release_zips_agree_with_the_list() {
        let app = here("zips");
        let zips = release_zips(&app.engine_dir());
        let builds: serde_json::Value = serde_json::from_str(&fs::read_to_string(app.engine_dir().join("meta/builds.json")).unwrap()).unwrap();
        assert_eq!(zips.len(), builds["builds"].as_array().unwrap().len());
        for z in &zips {
            assert!(z.url.starts_with("https://") && z.size > 0 && z.sha256.len() == 64 && z.md5.len() == 32, "{}", z.url);
        }
        let g = list(&app, &shipped()).into_iter().find(|f| f.kind == "game").unwrap();
        assert!(zips.iter().any(|z| (&z.url, z.size, &z.sha256, &z.md5) == (&g.urls[0], g.size, &g.sha256, &g.md5)));
        let _ = fs::remove_dir_all(&app.0);
    }

    #[test]
    fn checksums_are_the_files_own() {
        let app = here("sums");
        let p = app.0.join("abc.zip");
        fs::write(&p, b"abc").unwrap();
        let g = check(&p, &app.engine_dir()).unwrap();
        assert_eq!(g.md5, "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(g.sha256, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert!(!g.listed);
        let _ = fs::remove_dir_all(&app.0);
    }

    /// Answers one request per body, over HTTP on this computer.
    fn serve(bodies: Vec<&'static [u8]>) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for b in bodies {
                let (mut s, _) = l.accept().unwrap();
                let _ = s.read(&mut [0u8; 2048]);
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len());
                let _ = s.write_all(b);
            }
        });
        at
    }

    /// A file with other bytes is refused, by its size or either checksum, and the next address tried;
    /// the answer names the one the file came from.
    #[test]
    fn a_changed_download_is_refused() {
        let app = here("changed");
        let at = serve(vec![b"abd", b"abcd", b"abc", b"abc"]);
        let mut f = MirrorFile {
            id: String::new(), name: "abc".into(), kind: "game".into(), version: String::new(), file: "abc.zip".into(), size: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
            md5: "900150983cd24fb0d6963f7d28e17f72".into(), modified: String::new(),
            urls: vec![format!("{at}/other"), format!("{at}/bigger"), format!("{at}/right")],
        };
        let (go, dest) = (AtomicBool::new(false), app.0.join("abc.zip"));
        let g = download(&app, &go, &f, &dest, "").unwrap();
        assert_eq!((g.from, g.md5, g.listed), (format!("{at}/right"), f.md5.clone(), true));
        assert_eq!(fs::read(&dest).unwrap(), b"abc");
        fs::remove_file(&dest).unwrap();
        (f.md5, f.urls) = ("0".repeat(32), vec![format!("{at}/again")]);
        assert!(download(&app, &go, &f, &dest, "").unwrap_err().contains("not the expected file"));
        assert!(!dest.exists());
        let _ = fs::remove_dir_all(&app.0);
    }

    #[test]
    fn a_new_file_on_the_site_is_noticed() {
        let app = here("site");
        let f = list(&app, &shipped()).remove(0);
        let (size, date) = (f.size.to_string(), f.modified.clone());
        assert_eq!(same_file(&f, Some(&size), Some(&date)), "same");
        assert_eq!(same_file(&f, Some("87980928"), Some(&date)), "different");
        assert_eq!(same_file(&f, Some(&size), Some("Fri, 11 Dec 2026 01:55:50 GMT")), "different");
        assert_eq!(same_file(&f, None, Some(&date)), "unknown");
        assert_eq!(same_file(&f, Some(&size), None), "unknown");
        let _ = fs::remove_dir_all(&app.0);
    }

    /// Community Edition's own zip, where there's a copy (inputs/ isn't in git).
    #[test]
    fn takes_community_edition() {
        let z = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../inputs/ce-full/EV_Nova_Community_Edition.zip");
        if !z.is_file() {
            return;
        }
        let app = here("ce");
        let files = list(&app, &shipped());
        let g = check(&z, &app.engine_dir()).unwrap();
        assert_eq!((&g.sha256, &g.md5, g.listed), (&files[0].sha256, &files[0].md5, true));
        let (dir, b) = take_game(&app, &z).unwrap();
        assert_eq!(b.label, "ce-r4");
        assert!(dir.join("Nova Files").is_dir(), "{}", dir.display());
        let _ = fs::remove_dir_all(&app.0);
    }

    /// r5's zip, from its GitHub release: the list doesn't name it (escape-velocity.games has r4), so
    /// the player brings it, and it takes r4's place.
    #[test]
    fn takes_community_edition_r5() {
        let z = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../inputs/ce-r5/EV_Nova_Community_Edition.zip");
        if !z.is_file() {
            return;
        }
        let app = here("ce5");
        fs::create_dir_all(app.0.join("game/EV Nova")).unwrap();
        fs::write(app.0.join("game/EV Nova/EV Nova.exe"), b"r4").unwrap();
        let g = check(&z, &app.engine_dir()).unwrap();
        assert_eq!((g.listed, g.sha256_by.as_str()), (true, "GitHub"));
        let (dir, b) = take_game(&app, &z).unwrap();
        assert_eq!(b.label, "ce-r5");
        assert!(dir.starts_with(fs::canonicalize(app.0.join("game")).unwrap()), "{}", dir.display());
        assert!(!app.0.join("game.new").exists());
        let _ = fs::remove_dir_all(&app.0);
    }
}
