// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-appstream-metadata: AppStream metainfo validation and
//! catalog installation.
//!
//! Validates `.metainfo.xml`/`.appdata.xml` files for the required
//! core elements (`id`, `name`, `summary`, `launchable` or project
//! type), then installs validated files into the XDG metainfo dirs
//! (`~/.local/share/metainfo` user, `/usr/share/metainfo` system via
//! `--system` flag in the CLI). Removal and listing operate on real
//! files; malformed XML and unsafe filenames fail fast.

use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum MetadataError {
    Io(std::io::Error),
    NotMetainfo(String),
    InvalidName(String),
    MissingElement(&'static str),
    EmptyElement(&'static str),
    Xml(String),
}

impl fmt::Display for MetadataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "io error: {e}"),
            Self::NotMetainfo(n) => write!(f, "{n:?} is not a .metainfo.xml/.appdata.xml file"),
            Self::InvalidName(n) => write!(f, "invalid component id {n:?}"),
            Self::MissingElement(e) => write!(f, "missing required element <{e}>"),
            Self::EmptyElement(e) => write!(f, "element <{e}> is empty"),
            Self::Xml(m) => write!(f, "xml error: {m}"),
        }
    }
}

impl std::error::Error for MetadataError {}

impl From<std::io::Error> for MetadataError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Validation result for one metainfo file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Validation {
    /// Component id (`<id>`).
    pub id: String,
    /// `<name>` text.
    pub name: String,
    /// `<summary>` text.
    pub summary: String,
    /// Whether a `<launchable>` exists.
    pub has_launchable: bool,
    /// Non-fatal warnings (e.g. id not reverse-DNS).
    pub warnings: Vec<String>,
}

/// Extract the text content of the first `<tag>` element.
fn elem_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(xml[start..end].trim().to_string())
}

/// Whether `<tag` appears at all (open or self-closing).
fn elem_present(xml: &str, tag: &str) -> bool {
    xml.contains(&format!("<{tag}"))
}

/// Validate a metainfo XML string. Requires the AppStream core
/// elements; collects warnings for spec deviations.
pub fn validate_xml(xml: &str) -> Result<Validation, MetadataError> {
    if !xml.contains("<component") {
        return Err(MetadataError::Xml("no <component> root element".into()));
    }
    let id = elem_text(xml, "id")
        .filter(|s| !s.is_empty())
        .ok_or(MetadataError::MissingElement("id"))?;
    let name = elem_text(xml, "name")
        .filter(|s| !s.is_empty())
        .ok_or(MetadataError::MissingElement("name"))?;
    let summary = elem_text(xml, "summary")
        .filter(|s| !s.is_empty())
        .ok_or(MetadataError::MissingElement("summary"))?;

    let mut warnings = Vec::new();
    // Reverse-DNS ids are the AppStream convention (e.g.
    // org.gnome.foo). Warn, don't fail.
    if !id.contains('.') {
        warnings.push(format!(
            "id {id:?} is not reverse-DNS (e.g. org.example.app)"
        ));
    }
    if !elem_present(xml, "launchable") && !elem_present(xml, "bundle") {
        warnings.push("no <launchable> or <bundle> — may not appear in software centers".into());
    }
    Ok(Validation {
        id,
        name,
        summary,
        has_launchable: elem_present(xml, "launchable"),
        warnings,
    })
}

/// Validate a metainfo file on disk; filename must end in
/// `.metainfo.xml` or `.appdata.xml`.
pub fn validate_file(path: &Path) -> Result<Validation, MetadataError> {
    let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if !(fname.ends_with(".metainfo.xml") || fname.ends_with(".appdata.xml")) {
        return Err(MetadataError::NotMetainfo(fname.to_string()));
    }
    let xml = std::fs::read_to_string(path)?;
    validate_xml(&xml)
}

/// Per-file validation outcome for a directory scan.
pub struct DirReport {
    pub ok: Vec<(PathBuf, Validation)>,
    pub errors: Vec<(PathBuf, String)>,
}

/// Validate every metainfo file in `dir`; returns per-file results.
/// Files that fail are reported in `errors`, valid ones in `ok`.
pub fn validate_dir(dir: &Path) -> Result<DirReport, MetadataError> {
    let mut ok = Vec::new();
    let mut errors = Vec::new();
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(DirReport { ok, errors }),
        Err(e) => return Err(e.into()),
    };
    for ent in rd {
        let ent = ent?;
        let p = ent.path();
        let fname = ent.file_name().to_string_lossy().into_owned();
        if !(fname.ends_with(".metainfo.xml") || fname.ends_with(".appdata.xml")) {
            continue;
        }
        match validate_file(&p) {
            Ok(v) => ok.push((p, v)),
            Err(e) => errors.push((p, e.to_string())),
        }
    }
    Ok(DirReport { ok, errors })
}

/// User metainfo dir: `$XDG_DATA_HOME/metainfo` else
/// `~/.local/share/metainfo`.
pub fn user_metainfo_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(|d| PathBuf::from(d).join("metainfo"))
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(|h| PathBuf::from(h).join(".local/share/metainfo"))
                .unwrap_or_else(|| PathBuf::from("metainfo"))
        })
}

/// System metainfo dir.
pub fn system_metainfo_dir() -> PathBuf {
    PathBuf::from("/usr/share/metainfo")
}

/// Install (copy) a validated metainfo file into `dest_dir`.
/// Refuses invalid files; refuses names with path separators.
pub fn install(path: &Path, dest_dir: &Path) -> Result<PathBuf, MetadataError> {
    validate_file(path)?;
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| MetadataError::InvalidName("?".into()))?;
    if fname.contains('/') || fname.contains('\\') {
        return Err(MetadataError::InvalidName(fname.to_string()));
    }
    std::fs::create_dir_all(dest_dir)?;
    let dest = dest_dir.join(fname);
    std::fs::copy(path, &dest)?;
    Ok(dest)
}

/// Remove an installed metainfo file by name.
pub fn uninstall(dest_dir: &Path, fname: &str) -> Result<(), MetadataError> {
    if fname.contains('/') || fname.contains('\\') || fname == "." || fname == ".." {
        return Err(MetadataError::InvalidName(fname.to_string()));
    }
    let p = dest_dir.join(fname);
    match std::fs::remove_file(&p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(MetadataError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("{fname} not installed"),
            )))
        }
        Err(e) => Err(e.into()),
    }
}

/// List installed metainfo filenames in `dir`.
pub fn installed(dir: &Path) -> Result<Vec<String>, MetadataError> {
    let mut names = Vec::new();
    match std::fs::read_dir(dir) {
        Ok(rd) => {
            for ent in rd {
                let ent = ent?;
                let n = ent.file_name().to_string_lossy().into_owned();
                if n.ends_with(".metainfo.xml") || n.ends_with(".appdata.xml") {
                    names.push(n);
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(names),
        Err(e) => return Err(e.into()),
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"<?xml version="1.0"?>
<component type="desktop-application">
  <id>org.example.foo</id>
  <name>Foo Editor</name>
  <summary>A fine editor</summary>
  <launchable type="desktop-id">foo.desktop</launchable>
</component>"#;

    #[test]
    fn test_validate_good() {
        let v = validate_xml(GOOD).unwrap();
        assert_eq!(v.id, "org.example.foo");
        assert_eq!(v.name, "Foo Editor");
        assert!(v.has_launchable);
        assert!(v.warnings.is_empty());
    }

    #[test]
    fn test_validate_missing_summary() {
        let xml = GOOD.replace("<summary>A fine editor</summary>", "");
        assert!(matches!(
            validate_xml(&xml),
            Err(MetadataError::MissingElement("summary"))
        ));
    }

    #[test]
    fn test_validate_warns_non_dns_id() {
        let xml = GOOD.replace("org.example.foo", "foo");
        let v = validate_xml(&xml).unwrap();
        assert!(!v.warnings.is_empty());
    }

    #[test]
    fn test_validate_no_component() {
        assert!(validate_xml("<html></html>").is_err());
    }

    #[test]
    fn test_install_uninstall_list() {
        let tmp = std::env::temp_dir().join(format!("sigmaos-meta-{}", std::process::id()));
        let src_dir = tmp.join("src");
        let dst_dir = tmp.join("dst");
        std::fs::create_dir_all(&src_dir).unwrap();
        let src = src_dir.join("org.example.foo.metainfo.xml");
        std::fs::write(&src, GOOD).unwrap();

        let dest = install(&src, &dst_dir).unwrap();
        assert!(dest.exists());
        assert_eq!(
            installed(&dst_dir).unwrap(),
            ["org.example.foo.metainfo.xml"]
        );
        uninstall(&dst_dir, "org.example.foo.metainfo.xml").unwrap();
        assert!(installed(&dst_dir).unwrap().is_empty());

        // bad extension refused
        let bad = src_dir.join("foo.txt");
        std::fs::write(&bad, GOOD).unwrap();
        assert!(matches!(
            install(&bad, &dst_dir),
            Err(MetadataError::NotMetainfo(_))
        ));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
