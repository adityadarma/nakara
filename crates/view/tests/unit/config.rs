use nakara_core::Configuration;
use nakara_view::ViewConfig;

#[test]
fn defaults_are_valid() {
    let config = ViewConfig::new();
    assert_eq!(config.resolved_path().unwrap(), "views");
    assert_eq!(config.resolved_extension().unwrap(), "html");
    assert!(config.validate().is_ok());
}

#[test]
fn rejects_empty_path_and_bad_extensions() {
    assert!(ViewConfig::new().path("  ").validate().is_err());
    for extension in ["", ".html", "HTML", "a/b", "waytoolongextension1"] {
        assert!(
            ViewConfig::new().extension(extension).validate().is_err(),
            "{extension:?}"
        );
    }
    assert!(ViewConfig::new().extension("j2").validate().is_ok());
}
