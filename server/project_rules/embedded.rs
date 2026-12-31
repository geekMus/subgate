//! The same catalog drives first boot, offline imports and preset resets.
use std::collections::BTreeMap;
use std::sync::OnceLock;

use super::{Catalog, CatalogItem};

#[derive(rust_embed::RustEmbed)]
#[folder = "$CARGO_MANIFEST_DIR/rules/presets/"]
struct Packages;

struct Embedded {
    catalog: Catalog,
    files: BTreeMap<String, String>,
}

fn read_package(path: &str) -> String {
    let asset = Packages::get(path.strip_prefix("presets/").expect("invalid preset path"))
        .unwrap_or_else(|| panic!("missing preset {path}"));
    let content = String::from_utf8(asset.data.into_owned()).expect("preset must be UTF-8");
    super::normalize_newlines(&content)
}

fn embedded() -> &'static Embedded {
    static ASSETS: OnceLock<Embedded> = OnceLock::new();
    ASSETS.get_or_init(|| {
        let mut catalog: Catalog = serde_json::from_str(include_str!("../../rules/catalog.json"))
            .expect("invalid embedded rule catalog");
        super::valid_catalog(&catalog).expect("invalid embedded rule manifest");
        let mut files = BTreeMap::new();
        for item in &mut catalog.items {
            let content = read_package(&item.file);
            super::verify_item(item, &content).expect("stale routing preset digest");
            super::validate_dependencies(item, &content, &catalog.rule_sets)
                .expect("invalid routing preset dependencies");
            files.insert(item.file.clone(), content);
        }
        for set in &catalog.rule_sets {
            let content = read_package(&set.file);
            super::verify_rule_set_item(set, &content).expect("stale rule set digest");
            files.insert(set.file.clone(), content);
        }
        Embedded { catalog, files }
    })
}

pub fn embedded_catalog() -> &'static Catalog {
    &embedded().catalog
}

pub fn default_item() -> &'static CatalogItem {
    let catalog = embedded_catalog();
    catalog
        .items
        .iter()
        .find(|item| item.id == catalog.default_rule_id)
        .expect("missing primary routing preset")
}

pub fn embedded_content(file: &str) -> Option<&'static str> {
    embedded().files.get(file).map(String::as_str)
}

pub fn embedded_item_content(id: &str) -> Option<&'static str> {
    let item = embedded_catalog()
        .items
        .iter()
        .find(|item| item.id == id.trim())?;
    embedded_content(&item.file)
}
