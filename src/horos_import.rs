// SPDX-License-Identifier: LGPL-3.0-only
//! Moving from Horos: read a Horos (or OsiriX) library folder and bring its
//! images and key images into SekhmetX.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-core/src/horos.rs` (`locate`, `read_catalog`, `read_from`,
//! `decode_sop_uid`, `resolve_file`, the album join table), with its tests.
//! This file stays under Ruthos's licence, LGPL-3.0-only.
//!
//! A Horos library is a folder called `Horos Data` holding `Database.sql`
//! (a Core Data SQLite store) and `DATABASE.noindex`, where the images live
//! as numbered files. The store is never opened in place: it is copied, with
//! its write-ahead log, to a temporary folder and read from there, so Horos's
//! own files are not touched.
//!
//! The images are then opened through SekhmetX's normal folder scan, indexed
//! where they are (like any opened folder), Horos's key images are marked, its
//! study comments kept (where SekhmetX has none) and its albums made with their
//! studies. Smart albums keep their rule (made into a SekhmetX rule where it
//! can be, `smart_album::SmartRule::from_horos`); study status is left out.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use rusqlite::{Connection, OptionalExtension};

/// Series Horos writes for its own bookkeeping (measurements, reports,
/// annotations as structured reports). They are not images.
const HOROS_PRIVATE_SERIES: [&str; 4] =
    ["OsiriX ROI SR", "OsiriX Report SR", "OsiriX Annotations SR", "OsiriX No Autodeletion"];

/// Where a Horos library is.
#[derive(Debug, Clone, PartialEq)]
pub struct HorosLibrary {
    /// The `Horos Data` (or `OsiriX Data`) folder.
    pub data_dir: PathBuf,
    /// `Database.sql` inside it.
    pub database: PathBuf,
}

/// Find a Horos library from a folder the user picked: the `Horos Data`
/// folder itself, the folder that holds it, its `DATABASE.noindex`, or the
/// `Database.sql` file.
pub fn locate(picked: &Path) -> Option<HorosLibrary> {
    let mut candidates = vec![picked.to_path_buf()];
    if let Some(parent) = picked.parent() {
        candidates.push(parent.to_path_buf());
    }
    for name in ["Horos Data", "OsiriX Data", "Horos Data.noindex"] {
        candidates.push(picked.join(name));
    }
    for c in candidates {
        let db = if c.is_file() { c.clone() } else { c.join("Database.sql") };
        if db.is_file()
            && db.file_name().is_some_and(|n| n == "Database.sql")
            && let Some(dir) = db.parent()
        {
            return Some(HorosLibrary { data_dir: dir.to_path_buf(), database: db.clone() });
        }
    }
    None
}

/// An image as Horos recorded it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HorosImage {
    /// The file, when it could be found on this computer.
    pub file: Option<PathBuf>,
    /// The frame within the file (multi-frame images).
    pub frame: u32,
    pub key_image: bool,
    /// One of Horos's own structured reports (measurements, reports).
    pub horos_private: bool,
}

/// What was read from a Horos database.
#[derive(Debug, Clone, Default)]
pub struct HorosCatalog {
    pub studies: usize,
    pub images: Vec<HorosImage>,
    /// (study UID, its comments joined).
    pub comments: Vec<(String, String)>,
    /// (name, the UIDs of its studies) for ordinary albums.
    pub albums: Vec<(String, Vec<String>)>,
    /// Smart albums: (name, the Horos rule as written).
    pub smart_albums: Vec<(String, String)>,
}

impl HorosCatalog {
    /// Distinct image files to open (found on disk, not Horos's own files).
    pub fn files(&self) -> Vec<PathBuf> {
        let mut seen = HashSet::new();
        self.images
            .iter()
            .filter(|i| !i.horos_private)
            .filter_map(|i| i.file.clone())
            .filter(|f| seen.insert(f.clone()))
            .collect()
    }

    /// Images whose file was not found.
    pub fn missing(&self) -> usize {
        self.images.iter().filter(|i| !i.horos_private && i.file.is_none()).count()
    }

    /// Key images found on disk, as (file, frame).
    pub fn key_images(&self) -> Vec<(PathBuf, u32)> {
        self.images
            .iter()
            .filter(|i| i.key_image && !i.horos_private)
            .filter_map(|i| i.file.clone().map(|f| (f, i.frame)))
            .collect()
    }
}

/// Read a Horos database. The store is copied first, so a Horos that is
/// still running (on a shared drive, say) is not disturbed.
pub fn read_catalog(library: &HorosLibrary) -> Result<HorosCatalog> {
    let work = tempfile::Builder::new().prefix("sekhmetx-horos-").tempdir()?;
    let copy = work.path().join("Database.sql");
    std::fs::copy(&library.database, &copy)?;
    for suffix in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{suffix}", library.database.display()));
        if side.is_file() {
            std::fs::copy(&side, work.path().join(format!("Database.sql{suffix}")))?;
        }
    }
    let conn = Connection::open(&copy)?;
    read_from(&conn, &library.data_dir)
}

/// The columns a table has, upper case.
fn columns(conn: &Connection, table: &str) -> Result<HashSet<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info(\"{table}\")"))?;
    let names = stmt.query_map([], |r| r.get::<_, String>(1))?;
    Ok(names.flatten().map(|n| n.to_ascii_uppercase()).collect())
}

/// `column` if the table has it, otherwise `NULL`, so a Horos or OsiriX
/// version without the column still reads.
fn col(have: &HashSet<String>, name: &str) -> String {
    if have.contains(name) { name.to_string() } else { "NULL".to_string() }
}

/// Horos stores SOP Instance UIDs two characters to a byte: 1–10 are the
/// digits, 11 is the dot, 0 pads the end.
#[allow(dead_code)]
pub fn decode_sop_uid(bytes: &[u8]) -> Option<String> {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        for nibble in [b >> 4, b & 15] {
            match nibble {
                0 => {}
                1..=10 => s.push((b'0' + nibble - 1) as char),
                11 => s.push('.'),
                _ => return None,
            }
        }
    }
    (!s.is_empty()).then_some(s)
}

/// Every file under `DATABASE.noindex`, by file name. Horos files are
/// numbered (`1234.dcm`) and bucketed by a folder size the user could
/// change, so the index finds them whatever the bucket size was.
fn index_database_folder(data_dir: &Path) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    for e in walkdir::WalkDir::new(data_dir.join("DATABASE.noindex")).into_iter().flatten() {
        if e.file_type().is_file() {
            map.insert(e.file_name().to_string_lossy().to_string(), e.path().to_path_buf());
        }
    }
    map
}

/// Where an image's file is on this computer. Horos keeps files in its
/// database folder as numbered files; other files (imported in place) are
/// recorded by their Mac path, which is tried relative to the library in
/// case the whole folder was copied over.
fn resolve_file(
    data_dir: &Path,
    index: &HashMap<String, PathBuf>,
    path_number: Option<i64>,
    path_string: Option<&str>,
) -> Option<PathBuf> {
    if let Some(n) = path_number {
        return index.get(&format!("{n}.dcm")).cloned();
    }
    let p = path_string.filter(|p| !p.is_empty())?;
    if !p.starts_with('/') {
        return index.get(p).cloned();
    }
    // An absolute Mac path. Inside a Horos or OsiriX library: relative to
    // the one we have.
    for marker in ["/Horos Data/", "/OsiriX Data/"] {
        if let Some(i) = p.find(marker) {
            let rest = &p[i + marker.len()..];
            let f = rest.split('/').fold(data_dir.to_path_buf(), |acc, part| acc.join(part));
            if f.is_file() {
                return Some(f);
            }
        }
    }
    let local = PathBuf::from(p);
    local.is_file().then_some(local)
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool> {
    Ok(conn
        .query_row("SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?1", [name], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
        .is_some())
}

fn read_from(conn: &Connection, data_dir: &Path) -> Result<HorosCatalog> {
    for t in ["ZSTUDY", "ZSERIES", "ZIMAGE"] {
        if !table_exists(conn, t)? {
            bail!("this Database.sql is not a Horos or OsiriX database (it has no study table)");
        }
    }

    // Studies: their UIDs (for albums) and comments.
    let c = columns(conn, "ZSTUDY")?;
    let sql = format!(
        "SELECT Z_PK, {}, {}, {}, {}, {} FROM ZSTUDY",
        col(&c, "ZSTUDYINSTANCEUID"),
        col(&c, "ZCOMMENT"),
        col(&c, "ZCOMMENT2"),
        col(&c, "ZCOMMENT3"),
        col(&c, "ZCOMMENT4"),
    );
    let mut stmt = conn.prepare(&sql)?;
    let study_rows: Vec<(i64, String, String)> = stmt
        .query_map([], |r| {
            let comments: Vec<String> = (2..=5)
                .filter_map(|i| r.get::<_, Option<String>>(i).ok().flatten())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<String>>(1)?.unwrap_or_default().trim().to_string(),
                comments.join(" · "),
            ))
        })?
        .collect::<std::result::Result<_, _>>()?;
    drop(stmt);
    let studies = study_rows.len();
    let comments: Vec<(String, String)> = study_rows
        .iter()
        .filter(|(_, uid, c)| !uid.is_empty() && !c.is_empty())
        .map(|(_, uid, c)| (uid.clone(), c.clone()))
        .collect();
    let uid_of: HashMap<i64, String> = study_rows.iter().map(|(pk, uid, _)| (*pk, uid.clone())).collect();

    // Series: whether each is Horos's own.
    let c = columns(conn, "ZSERIES")?;
    let mut stmt = conn.prepare(&format!("SELECT Z_PK, {} FROM ZSERIES", col(&c, "ZNAME")))?;
    let private_series: HashSet<i64> = stmt
        .query_map([], |r| {
            let name: String = r.get::<_, Option<String>>(1)?.unwrap_or_default();
            Ok((r.get::<_, i64>(0)?, HOROS_PRIVATE_SERIES.iter().any(|p| name.eq_ignore_ascii_case(p))))
        })?
        .flatten()
        .filter(|(_, private)| *private)
        .map(|(pk, _)| pk)
        .collect();
    drop(stmt);

    // Images.
    let index = index_database_folder(data_dir);
    let c = columns(conn, "ZIMAGE")?;
    let sql = format!(
        "SELECT {}, {}, {}, {}, {} FROM ZIMAGE",
        col(&c, "ZSERIES"),
        col(&c, "ZPATHNUMBER"),
        col(&c, "ZPATHSTRING"),
        col(&c, "ZSTOREDISKEYIMAGE"),
        col(&c, "ZFRAMEID"),
    );
    let mut stmt = conn.prepare(&sql)?;
    let images: Vec<HorosImage> = stmt
        .query_map([], |r| {
            let series_pk: Option<i64> = r.get(0)?;
            let path_number: Option<i64> = r.get(1).ok().flatten();
            let path_string: Option<String> = r.get(2).ok().flatten();
            Ok(HorosImage {
                file: resolve_file(data_dir, &index, path_number, path_string.as_deref()),
                frame: r.get::<_, Option<i64>>(4).ok().flatten().unwrap_or(0).max(0) as u32,
                key_image: r.get::<_, Option<i64>>(3).ok().flatten().unwrap_or(0) != 0,
                horos_private: series_pk.is_some_and(|s| private_series.contains(&s)),
            })
        })?
        .collect::<std::result::Result<_, _>>()?;
    drop(stmt);

    // Albums, and the join table between albums and studies. Core Data
    // names the join table after entity numbers that differ between versions,
    // so it is found by its two columns (Ruthos `album_join_table`).
    let mut albums = Vec::new();
    let mut smart_albums = Vec::new();
    if table_exists(conn, "ZALBUM")? {
        let c = columns(conn, "ZALBUM")?;
        let sql = format!(
            "SELECT Z_PK, {}, {}, {} FROM ZALBUM",
            col(&c, "ZNAME"),
            col(&c, "ZSMARTALBUM"),
            col(&c, "ZPREDICATESTRING")
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows: Vec<(i64, String, bool, String)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    r.get::<_, Option<i64>>(2).ok().flatten().unwrap_or(0) != 0,
                    r.get::<_, Option<String>>(3).ok().flatten().unwrap_or_default(),
                ))
            })?
            .collect::<std::result::Result<_, _>>()?;
        drop(stmt);
        let mut members: HashMap<i64, Vec<String>> = HashMap::new();
        if let Some((table, album_col, study_col)) = album_join_table(conn)? {
            let mut stmt = conn.prepare(&format!("SELECT \"{album_col}\", \"{study_col}\" FROM \"{table}\""))?;
            for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
                let (a, st) = row?;
                if let Some(uid) = uid_of.get(&st).filter(|u| !u.is_empty()) {
                    members.entry(a).or_default().push(uid.clone());
                }
            }
        }
        for (pk, name, smart, rule) in rows {
            if smart {
                if !name.trim().is_empty() {
                    smart_albums.push((name.trim().to_string(), rule));
                }
            } else if !name.trim().is_empty() {
                albums.push((name.trim().to_string(), members.remove(&pk).unwrap_or_default()));
            }
        }
    }

    Ok(HorosCatalog { studies, images, comments, albums, smart_albums })
}

/// The many-to-many table between albums and studies: a `Z_…` table with
/// one column ending in ALBUMS and one ending in STUDIES (Ruthos).
fn album_join_table(conn: &Connection) -> Result<Option<(String, String, String)>> {
    let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'Z\\_%' ESCAPE '\\'")?;
    let tables: Vec<String> = stmt.query_map([], |r| r.get(0))?.flatten().collect();
    for t in tables {
        let cols = columns(conn, &t)?;
        let album = cols.iter().find(|c| c.starts_with("Z_") && c.ends_with("ALBUMS"));
        let study = cols.iter().find(|c| c.starts_with("Z_") && c.ends_with("STUDIES"));
        if let (Some(a), Some(s)) = (album, study) {
            return Ok(Some((t, a.clone(), s.clone())));
        }
    }
    Ok(None)
}


#[cfg(test)]
mod tests {
    use super::*;

    // From Ruthos horos.rs tests.
    #[test]
    fn sop_uids_are_decoded_two_digits_to_a_byte() {
        // "1.2.3": 1 -> 2, '.' -> 11, 2 -> 3, '.' -> 11, 3 -> 4, pad 0.
        assert_eq!(decode_sop_uid(&[0x2B, 0x3B, 0x40]).as_deref(), Some("1.2.3"));
        assert_eq!(decode_sop_uid(&[0x1B, 0xA0]).as_deref(), Some("0.9"));
        assert_eq!(decode_sop_uid(&[0xFF]), None);
        assert_eq!(decode_sop_uid(&[0x00]), None);
    }

    /// A minimal Horos library: Database.sql with the Core Data tables, two
    /// numbered files in DATABASE.noindex, one key image, one Horos-private
    /// series and one missing file.
    #[test]
    fn reads_a_minimal_horos_library() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("Horos Data");
        let bucket = data.join("DATABASE.noindex").join("10000");
        std::fs::create_dir_all(&bucket).unwrap();
        std::fs::write(bucket.join("1.dcm"), b"x").unwrap();
        std::fs::write(bucket.join("2.dcm"), b"x").unwrap();
        std::fs::write(bucket.join("3.dcm"), b"x").unwrap();
        let conn = Connection::open(data.join("Database.sql")).unwrap();
        conn.execute_batch(
            "CREATE TABLE ZSTUDY (Z_PK INTEGER PRIMARY KEY, ZSTUDYINSTANCEUID TEXT, ZCOMMENT TEXT, ZCOMMENT2 TEXT);
             CREATE TABLE ZSERIES (Z_PK INTEGER PRIMARY KEY, ZSTUDY INTEGER, ZNAME TEXT);
             CREATE TABLE ZIMAGE (Z_PK INTEGER PRIMARY KEY, ZSERIES INTEGER, ZPATHNUMBER INTEGER,
                                  ZPATHSTRING TEXT, ZSTOREDISKEYIMAGE INTEGER);
             CREATE TABLE ZALBUM (Z_PK INTEGER PRIMARY KEY, ZNAME TEXT, ZSMARTALBUM INTEGER, ZPREDICATESTRING TEXT);
             CREATE TABLE Z_3STUDIES (Z_3ALBUMS INTEGER, Z_5STUDIES INTEGER);
             INSERT INTO ZSTUDY VALUES (1, '2.25.71', 'follow up', NULL), (2, '2.25.72', NULL, '');
             INSERT INTO ZSERIES VALUES (1, 1, 'Axial'), (2, 1, 'OsiriX ROI SR');
             INSERT INTO ZIMAGE VALUES (1, 1, 1, NULL, 1), (2, 1, 2, NULL, 0),
                                       (3, 2, 3, NULL, 0), (4, 1, 99, NULL, 0);
             INSERT INTO ZALBUM VALUES (1, 'Teaching', 0, NULL), (2, 'Last week', 1, 'date >= CAST($NSDATE_WEEK, \"NSDate\")');
             INSERT INTO Z_3STUDIES VALUES (1, 2);",
        )
        .unwrap();
        drop(conn);

        // Found from the folder that holds `Horos Data`.
        let lib = locate(dir.path()).expect("library found");
        assert_eq!(lib.data_dir, data);
        let cat = read_catalog(&lib).unwrap();
        assert_eq!(cat.studies, 2);
        assert_eq!(cat.smart_albums, vec![("Last week".to_string(), "date >= CAST($NSDATE_WEEK, \"NSDate\")".to_string())]);
        assert_eq!(cat.comments, vec![("2.25.71".to_string(), "follow up".to_string())]);
        assert_eq!(cat.albums, vec![("Teaching".to_string(), vec!["2.25.72".to_string()])]);
        let files = cat.files();
        assert_eq!(files.len(), 2, "the private SR series is left out: {files:?}");
        assert!(files.contains(&bucket.join("1.dcm")) && files.contains(&bucket.join("2.dcm")));
        assert_eq!(cat.missing(), 1, "99.dcm is not on disk");
        assert_eq!(cat.key_images(), vec![(bucket.join("1.dcm"), 0)]);
    }

    #[test]
    fn a_folder_without_a_horos_database_is_not_a_library() {
        let dir = tempfile::tempdir().unwrap();
        assert!(locate(dir.path()).is_none());
    }
}
