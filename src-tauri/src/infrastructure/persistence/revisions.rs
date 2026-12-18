use crate::application::revisions::{Error, Registry};
use std::fs;
use std::io::Write;
use std::path::Path;

pub fn open(dir: &Path) -> Registry {
    let path = dir.join("app-presets.json");
    let initial = match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Default::default()),
        Err(_) => None,
    };
    Registry::new(initial, move |catalog| {
        let bytes = serde_json::to_vec(catalog).map_err(|_| Error::Storage)?;
        // Never evict a revision that a retry might still need.
        if bytes.len() > 32 * 1024 * 1024 {
            return Err(Error::Limit);
        }
        let tmp = path.with_extension("json.tmp");
        let mut options = fs::OpenOptions::new();
        options.create(true).truncate(true).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&tmp).map_err(|_| Error::Storage)?;
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|_| Error::Storage)?;
        drop(file);
        fs::rename(tmp, &path).map_err(|_| Error::Storage)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::revisions::Revision;
    use serde_json::json;
    use sha2::{Digest, Sha256};

    fn design(width: u32, text: &str) -> Revision {
        let raw = json!({"width_mm": width,"height_mm":40,"elements":[
            {"type":"text","x":1,"y":1,"w":30,"h":10,"text":text}
        ]});
        let hash = format!("{:x}", Sha256::digest(serde_json_canonicalizer::to_vec(&raw).unwrap()));
        Revision::verified("label", &hash, raw).unwrap()
    }

    #[test]
    fn restart_retains_pins_and_stale_consent_cannot_override_a_newer_design() {
        let dir = std::env::temp_dir().join(format!("ixprint-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let store = open(&dir);
        let a = design(60, "A");
        let b = design(60, "B");
        let c = design(80, "C");
        store.register("app", "label", &a, None).unwrap();
        let snapshot = store.resolve("app", "label", None, None).unwrap();
        assert!(matches!(
            store.register("app", "label", &c, None),
            Err(Error::Confirm { .. })
        ));
        store.register("app", "label", &b, None).unwrap();
        assert_eq!(store.register("app", "label", &c, Some(&a.hash)), Err(Error::Changed));
        let reopened = open(&dir);
        assert_eq!(reopened.resolve("app", "label", None, None).unwrap().0.revision, b.hash);
        assert_eq!(
            reopened.resolve("app", "label", Some(&a.hash), None).unwrap().1.design,
            snapshot.1.design
        );
        let file = dir.join("app-presets.json");
        fs::write(&file, "broken").unwrap();
        assert_eq!(open(&dir).register("app", "label", &c, None), Err(Error::Storage));
        assert_eq!(fs::read_to_string(file).unwrap(), "broken");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_persistence_does_not_publish_the_revision() {
        let store = Registry::new(Some(Default::default()), |_| Err(Error::Storage));
        assert_eq!(
            store.register("app", "label", &design(60, "A"), None),
            Err(Error::Storage)
        );
        assert!(store.list("app").unwrap().is_empty());
    }
}
