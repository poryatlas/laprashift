use super::*;

#[test]
fn lookup_problems_are_not_reported_as_missing_installs() {
    assert_eq!(installation(Ok(())), Installation::Found);
    for reason in [
        "discord_missing",
        "t3_missing",
        "telegram_missing",
        "codex_missing",
    ] {
        assert_eq!(installation(Err(reason)), Installation::Missing);
    }
    assert_eq!(installation(Err("codex_updated")), Installation::Updated);
    assert_eq!(
        installation(Err("ambiguous_target")),
        Installation::Ambiguous
    );
    for reason in ["access_denied", "instance_unknown", "invalid_target"] {
        assert_eq!(installation(Err(reason)), Installation::Unknown);
    }
}

#[test]
fn only_the_exact_portable_launcher_name_is_checked() {
    let folder = Path::new(r"C:\portable\release\laprashift");
    for location in [
        Path::new(r"C:\portable\release\laprashift\10808 应用启动台.exe"),
        Path::new(r"C:\portable\release\10808 应用启动台.exe"),
        Path::new(r"C:\portable\10808 应用启动台.exe"),
    ] {
        assert_eq!(legacy(folder, |path| Some(path == location)), Some(true));
    }
    assert_eq!(legacy(folder, |_| None), None);
}

#[test]
fn discovery_never_walks_children_siblings_or_distant_ancestors() {
    let folder = Path::new(r"C:\other\a\b\portable");
    let mut visited = Vec::new();
    let result = legacy(folder, |path| {
        visited.push(path.to_owned());
        Some(false)
    });
    assert_eq!(result, Some(false));
    assert_eq!(
        visited,
        [
            Path::new(r"C:\other\a\b\portable\10808 应用启动台.exe"),
            Path::new(r"C:\other\a\b\10808 应用启动台.exe"),
            Path::new(r"C:\other\a\10808 应用启动台.exe"),
        ]
    );
}
