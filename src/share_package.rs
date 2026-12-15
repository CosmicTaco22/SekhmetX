// SPDX-License-Identifier: LGPL-3.0-only
//! A share package: one study in a folder (or a zip) anyone can open.
//!
//! Ported from Ruthos (github.com/Ruthos/Ruthos64, LGPL-3.0-only),
//! `crates/ruthos-core/src/package.rs` (`folder_name`, `escape`, `link`,
//! `read_me`, `free_name`, `add_to_zip`, the `.partial` folder that takes its
//! real name only when complete, and its tests). This file stays under
//! Ruthos's licence.
//!
//! The folder holds the study as standard DICOM with a DICOMDIR
//! (`crate::dicomdir_write`), so any viewer or PACS can read it, the key
//! images as plain pictures, and a "Read me first" page that opens on a
//! phone, a Mac or a computer that refuses programs from a stick.
//!
//! Differences from Ruthos (see `DEVIATIONS.md`): the viewer program is not
//! put in the package (SekhmetX has no portable mode yet), measurements go as
//! the DICOM reports saved in the study rather than a notes file, key images
//! are PNG snapshots rather than JPEG, and the owner-name option (veterinary)
//! is left out.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

pub const READ_ME_NAME: &str = "Read me first.html";
pub const KEY_IMAGES_DIR: &str = "Key images";

/// A picture for people without a DICOM viewer.
#[derive(Debug, Clone)]
pub struct KeyPicture {
    pub caption: String,
    /// A PNG file to copy.
    pub png: PathBuf,
}

/// One line of the page per study.
#[derive(Debug, Clone)]
pub struct StudyLine {
    pub date: String,
    pub what: String,
    pub images: usize,
}

/// What goes on the page.
#[derive(Debug, Clone, Default)]
pub struct Page {
    pub title: String,
    pub patient: String,
    pub studies: Vec<StudyLine>,
}

/// A name Windows, macOS and a FAT stick all accept.
pub fn folder_name(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = joined.chars().take(64).collect();
    let name = cut.trim().trim_end_matches('.').trim().to_string();
    if name.is_empty() {
        "Images".to_string()
    } else {
        name
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn link(path: &str) -> String {
    path.replace('%', "%25").replace(' ', "%20").replace('#', "%23")
}

/// A name beside others that does not collide with them.
pub fn free_name(parent: &Path, name: &str, extension: &str) -> PathBuf {
    let mut candidate = parent.join(format!("{name}{extension}"));
    let mut n = 2;
    while candidate.exists() {
        candidate = parent.join(format!("{name} ({n}){extension}"));
        n += 1;
    }
    candidate
}

/// The page that works on anything, with or without a DICOM viewer.
fn read_me(page: &Page, pictures: &[(String, String)]) -> String {
    use crate::i18n::{l, lf};
    let mut studies = format!("<h1>{}</h1>\n<ul>\n", escape(page.patient.trim()));
    for s in &page.studies {
        let date = if s.date.is_empty() { l("Date not recorded", "Fecha no registrada").to_string() } else { s.date.clone() };
        studies.push_str(&format!(
            "<li>{}: {} ({})</li>\n",
            escape(&date),
            escape(&s.what),
            escape(&lf("{n} images", "{n} imágenes", &[("n", &s.images)]))
        ));
    }
    studies.push_str("</ul>\n");
    let mut gallery = String::new();
    if !pictures.is_empty() {
        gallery.push_str(&format!("<h2>{}</h2>\n", escape(l("Key images", "Imágenes clave"))));
        for (file, caption) in pictures {
            gallery.push_str(&format!(
                "<figure><img src=\"{}\" alt=\"{}\"><figcaption>{}</figcaption></figure>\n",
                link(file),
                escape(caption),
                escape(caption)
            ));
        }
    }
    let open = format!(
        "<h2>{}</h2>\n<p>{}</p>\n<p>{}</p>\n",
        escape(l("See every image", "Ver todas las imágenes")),
        escape(l(
            "Open the DICOMDIR file in this folder with any DICOM viewer. Your doctor or hospital can also load the DICOM folder into their system.",
            "Abra el archivo DICOMDIR de esta carpeta con cualquier visor DICOM. Su médico u hospital también puede cargar la carpeta DICOM en su sistema.",
        )),
        escape(l(
            "If this came as a zip file, extract it first and open the extracted folder.",
            "Si le llegó como archivo zip, descomprímalo primero y abra la carpeta extraída.",
        )),
    );
    let made = escape(&lf(
        "Made with SekhmetX {v}, a free DICOM viewer. It is not a medical device.",
        "Hecho con SekhmetX {v}, un visor DICOM gratuito. No es un dispositivo médico.",
        &[("v", &env!("CARGO_PKG_VERSION"))],
    ));
    format!(
        "<!doctype html>\n<html lang=\"{}\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{}</title>\n<style>\n\
         body{{font:17px/1.5 system-ui,sans-serif;max-width:46rem;margin:0 auto;padding:1.5rem 1rem;color:#1b1f24;background:#fff}}\n\
         h1{{font-size:1.7rem;margin:0 0 .4rem}}h2{{font-size:1.2rem;margin-top:2rem}}\n\
         ul{{padding-left:1.2rem}}img{{max-width:100%;height:auto;background:#000}}\n\
         figure{{margin:0 0 1.2rem}}figcaption{{font-size:.9rem;color:#555}}\n\
         footer{{margin-top:2.5rem;font-size:.8rem;color:#777}}\n\
         </style></head>\n<body>\n{studies}{gallery}{open}<footer>{made}</footer>\n</body></html>\n",
        crate::i18n::current().code(),
        escape(&page.title)
    )
}

/// Fill `work` (made here): the study as DICOM with a DICOMDIR, the key
/// pictures and the page.
fn build(study: &crate::dicom_index::Study, page: &Page, pictures: &[KeyPicture], work: &Path) -> Result<usize> {
    std::fs::create_dir_all(work)?;
    let n = crate::dicomdir_write::export_study(study, work)?;
    let mut files = Vec::new();
    if !pictures.is_empty() {
        std::fs::create_dir_all(work.join(KEY_IMAGES_DIR))?;
        for (i, p) in pictures.iter().enumerate() {
            let file = format!("{KEY_IMAGES_DIR}/{:03}.png", i + 1);
            std::fs::copy(&p.png, work.join(&file)).with_context(|| format!("copy {}", p.png.display()))?;
            files.push((file, p.caption.clone()));
        }
    }
    std::fs::write(work.join(READ_ME_NAME), read_me(page, &files))?;
    Ok(n)
}

/// Write a package as a folder inside `parent`; where it went and how many
/// DICOM files it holds.
pub fn write_folder(
    study: &crate::dicom_index::Study,
    page: &Page,
    pictures: &[KeyPicture],
    parent: &Path,
) -> Result<(PathBuf, usize)> {
    let target = free_name(parent, &folder_name(&page.title), "");
    let work = target.with_file_name(format!("{}.partial", target.file_name().unwrap_or_default().to_string_lossy()));
    let _ = std::fs::remove_dir_all(&work);
    let result = build(study, page, pictures, &work).and_then(|n| {
        std::fs::rename(&work, &target)?;
        Ok(n)
    });
    match result {
        Ok(n) => Ok((target, n)),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&work);
            Err(e)
        }
    }
}

fn add_to_zip(
    zip: &mut zip::ZipWriter<std::fs::File>,
    from: &Path,
    name: &str,
    options: zip::write::SimpleFileOptions,
) -> Result<()> {
    if from.is_dir() {
        zip.add_directory(format!("{name}/"), options)?;
        let mut entries: Vec<PathBuf> = std::fs::read_dir(from)?.flatten().map(|e| e.path()).collect();
        entries.sort();
        for entry in entries {
            let leaf = entry.file_name().unwrap_or_default().to_string_lossy().to_string();
            add_to_zip(zip, &entry, &format!("{name}/{leaf}"), options)?;
        }
    } else {
        zip.start_file(name, options)?;
        std::io::copy(&mut std::fs::File::open(from)?, zip)?;
    }
    Ok(())
}

/// Write a package as a zip file, `path`, holding one folder; how many DICOM
/// files it holds.
pub fn write_zip(study: &crate::dicom_index::Study, page: &Page, pictures: &[KeyPicture], path: &Path) -> Result<usize> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let scratch = std::env::temp_dir().join(format!("sekhmetx-package-{}-{nanos}", std::process::id()));
    let name = folder_name(&page.title);
    let unfinished = path.with_extension("zip.partial");
    let result = (|| -> Result<usize> {
        let folder = scratch.join(&name);
        let n = build(study, page, pictures, &folder)?;
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&unfinished)?);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .large_file(true);
        add_to_zip(&mut zip, &folder, &name, options)?;
        let mut file = zip.finish()?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        std::fs::rename(&unfinished, path)?;
        Ok(n)
    })();
    let _ = std::fs::remove_dir_all(&scratch);
    if result.is_err() {
        let _ = std::fs::remove_file(&unfinished);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ruthos `names_suit_any_disk`.
    #[test]
    fn names_suit_any_disk() {
        assert_eq!(folder_name("Bella CT 5 Nov 2026"), "Bella CT 5 Nov 2026");
        assert_eq!(folder_name("A/B: C?"), "A B C");
        assert_eq!(folder_name("..."), "Images");
        assert_eq!(folder_name("trailing dot."), "trailing dot");
    }

    /// Ruthos `the_page_cannot_be_broken_by_a_name`.
    #[test]
    fn the_page_cannot_be_broken_by_a_name() {
        assert_eq!(escape("<b>&\""), "&lt;b&gt;&amp;&quot;");
        assert_eq!(link("Key images/001.png"), "Key%20images/001.png");
        let page = Page {
            title: "T".into(),
            patient: "<script>".into(),
            studies: vec![StudyLine { date: "2026-10-15".into(), what: "CT & more".into(), images: 3 }],
        };
        let html = read_me(&page, &[("Key images/001.png".into(), "Axial \"1\"".into())]);
        assert!(html.contains("&lt;script&gt;") && !html.contains("<script>"));
        assert!(html.contains("CT &amp; more") && html.contains("Key%20images/001.png"));
    }

    /// A folder and a zip, each with the DICOMDIR, the pictures and the page;
    /// no half-written `.partial` left behind.
    #[test]
    fn a_package_is_written_whole() {
        let src = tempfile::tempdir().unwrap();
        let study = crate::dicomdir_write::tests::two_image_study(src.path());
        let pic = src.path().join("k.png");
        image::save_buffer(&pic, &[0u8; 16], 2, 2, image::ColorType::Rgba8).unwrap();
        let pictures = vec![KeyPicture { caption: "Axial · Image 1".into(), png: pic }];
        let page = Page { title: "Phantom: OT 2026-10-15".into(), patient: "PHANTOM DIR".into(), studies: vec![] };
        let out = tempfile::tempdir().unwrap();
        let (folder, n) = write_folder(&study, &page, &pictures, out.path()).unwrap();
        assert_eq!((folder.file_name().unwrap().to_str().unwrap(), n), ("Phantom OT 2026-10-15", 2));
        for f in ["DICOMDIR", READ_ME_NAME, "Key images/001.png", "DICOM/PT000001/ST000001/SE000001/IM000002"] {
            assert!(folder.join(f).is_file(), "{f}");
        }
        let (again, _) = write_folder(&study, &page, &pictures, out.path()).unwrap();
        assert!(again.ends_with("Phantom OT 2026-10-15 (2)"), "{again:?}");

        let zip_path = out.path().join("share.zip");
        assert_eq!(write_zip(&study, &page, &pictures, &zip_path).unwrap(), 2);
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap();
        let names: Vec<String> = (0..zip.len()).map(|i| zip.by_index(i).unwrap().name().unwrap().to_string()).collect();
        assert!(names.contains(&"Phantom OT 2026-10-15/Read me first.html".to_string()), "{names:?}");
        assert!(names.contains(&"Phantom OT 2026-10-15/DICOMDIR".to_string()));
        let left: Vec<_> = std::fs::read_dir(out.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert!(!left.iter().any(|n| n.to_string_lossy().contains(".partial")), "{left:?}");
    }

    #[test]
    fn a_name_beside_others_is_free() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Study")).unwrap();
        std::fs::write(dir.path().join("Study (2).zip"), b"").unwrap();
        assert_eq!(free_name(dir.path(), "Study", ""), dir.path().join("Study (2)"));
        assert_eq!(free_name(dir.path(), "Study", ".zip"), dir.path().join("Study.zip"));
        assert_eq!(free_name(dir.path(), "Study (2)", ".zip"), dir.path().join("Study (2) (2).zip"));
    }
}
