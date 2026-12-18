//! The page's components and stylesheet, built into the plugin, for
//! `diff assets` and `diff asset <name>`. The files in static/ stay the source.

pub const ASSETS: &[(&str, &str)] = &[
    ("diff-file.js", include_str!("../static/diff-file.js")),
    ("diff-files.js", include_str!("../static/diff-files.js")),
    ("diff.css", include_str!("../static/diff.css")),
];

pub fn names() -> impl Iterator<Item = &'static str> {
    ASSETS.iter().map(|(n, _)| *n)
}

pub fn get(name: &str) -> Option<&'static str> {
    ASSETS.iter().find(|(n, _)| *n == name).map(|(_, body)| *body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_body_matches_its_file_and_unknown_names_are_refused() {
        assert_eq!(names().collect::<Vec<_>>(), ["diff-file.js", "diff-files.js", "diff.css"]);
        for n in names() {
            let on_disk = std::fs::read_to_string(format!("{}/static/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap();
            assert_eq!(get(n), Some(on_disk.as_str()), "{n}");
        }
        assert!(get("diff-file.js").unwrap().contains("customElements.define(\"diff-file\""));
        assert_eq!(get("nope.js"), None);
        assert_eq!(get("../Cargo.toml"), None);
    }
}
