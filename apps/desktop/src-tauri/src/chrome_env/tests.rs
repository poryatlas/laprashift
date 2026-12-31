//! Synthetic fixtures only. No executables, process inspection, registry,
//! Chrome data, external sockets or terminate calls are needed.
use super::*;
use serde_json::json;
use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;
use windows_sys::Win32::NetworkManagement::IpHelper::MIB_TCP_STATE_ESTAB;

#[test]
fn reopening_renaming_and_unlinking_preserve_two_synthetic_profiles() {
    use std::fs;
    let base = std::env::temp_dir().join(format!("LS-test-{}", unique_id().unwrap()));
    fs::create_dir(&base).unwrap();
    let mut repo = Repository::open(&base).unwrap();
    repo.save(None, "A".into(), entry().choice).unwrap();
    repo.save(None, "B".into(), entry().choice).unwrap();
    let first = repo.entries()[0].clone();
    let second = repo.entries()[1].clone();
    assert_ne!(first.id, second.id);
    assert_ne!(first.directory, second.directory);
    let a = repo.profile(&first).unwrap().path;
    let b = repo.profile(&second).unwrap().path;
    let marker = a.join("synthetic-marker");
    fs::write(&marker, b"fixture").unwrap();
    repo.save(Some(&first.id), "A1".into(), entry().choice)
        .unwrap();
    drop(repo);

    let mut repo = Repository::open(&base).unwrap();
    let saved = repo.entry(&first.id).unwrap();
    assert_eq!(saved.name, "A1");
    let profile = repo.profile(saved).unwrap();
    assert_eq!(profile.path, a);
    assert!(profile.writable().is_ok());
    drop(profile);
    assert!(repo
        .profile(&Entry {
            directory: second.directory,
            ..first.clone()
        })
        .is_err());
    repo.remove(&first.id).unwrap();
    drop(repo);

    let repo = Repository::open(&base).unwrap();
    assert_eq!(repo.entries().len(), 1);
    assert_eq!(repo.profile(&second).unwrap().path, b);
    assert_eq!(fs::read(&marker).unwrap(), b"fixture");
    drop(repo);
    fs::remove_file(marker).unwrap();
    fs::remove_dir(a).unwrap();
    fs::remove_dir(b).unwrap();
    let root = base.join("ChromeEnvironments");
    fs::remove_file(root.join("environments.json")).unwrap();
    fs::remove_dir(root).unwrap();
    fs::remove_dir(base).unwrap();
}

fn entry() -> Entry {
    Entry {
        id: "0123456789abcdef0123456789abcdef".to_owned(),
        name: "工作 A".to_owned(),
        choice: Choice {
            port: Some(8080),
            named: Some((1, "公司".to_owned())),
        },
        directory: (12345, 98765),
    }
}

#[test]
fn reject_paths_unknown_fields_duplicates_and_invalid_metadata() {
    let valid = json!({"version":1, "entries":[entry()]});
    let load = |v: &serde_json::Value| storage::decode(&serde_json::to_vec(v).unwrap());
    let data = load(&valid).unwrap();
    assert_eq!(data[0].directory, entry().directory);
    assert_eq!(data[0].choice, entry().choice);
    for id in [
        "",
        "..",
        r"C:\Users\other",
        "123456789abcdef0123456789abcdef.",
        "AA23456789abcdef0123456789abcdef",
    ] {
        let mut v = valid.clone();
        v["entries"][0]["id"] = json!(id);
        assert!(load(&v).is_err());
    }
    for fields in [
        json!({"path":r"C:\other"}),
        json!({"args":["--extra"]}),
        json!({"directory":[2,0]}),
        json!({"choice":{"port":8080}}),
        json!({"choice":{"named":null}}),
        json!({"choice":{"port":null,"named":[2,"工作"]}}),
        json!({"choice":{"port":0}}),
    ] {
        let mut v = valid.clone();
        v["entries"][0]
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        assert!(load(&v).is_err());
    }
    assert!(load(&json!({"version":2,"entries":[]})).is_err());
    assert!(load(&json!({"version":1,"entries":[entry(),entry()]})).is_err());
}

#[test]
fn labels_are_presentation_only_and_never_arguments() {
    let prior = [entry()];
    assert!(storage::check_name("工作 A", Some(&prior[0].id), &prior).is_ok());
    assert_eq!(
        storage::check_name("工作 a", None, &prior),
        Err("chrome_env_duplicate")
    );
    for name in [
        "",
        "  ",
        " A",
        "../Chrome",
        "x\ny",
        "--port=5",
        &"a".repeat(33),
    ] {
        assert_eq!(
            storage::check_name(name, None, &prior),
            Err("chrome_env_name")
        );
    }
    let path = Path::new(r"C:\Test Folder\ChromeEnvironments\0123456789abcdef0123456789abcdef");
    let arg = format!("--user-data-dir={}", path.display());
    assert_eq!(
        runtime::arguments(path, Route::Inherit).unwrap(),
        [arg.clone(), "--no-first-run".to_owned()]
    );
    let route = Route::from_port(Some(8080)).unwrap();
    assert_eq!(
        runtime::arguments(path, route).unwrap(),
        [
            arg,
            "--no-first-run".to_owned(),
            "--proxy-server=http://127.0.0.1:8080".to_owned()
        ]
    );
}

#[test]
fn named_routes_require_the_expected_binding_and_manual_ports_never_bind() {
    let lookup = |_| Ok(("公司".to_owned(), 8080));
    assert_eq!(
        Choice::resolve(Some(8080), Some(1), lookup).unwrap(),
        entry().choice
    );
    for port in [None, Some(8081)] {
        assert_eq!(
            Choice::resolve(port, Some(1), lookup),
            Err("endpoint_changed")
        );
    }
    assert_eq!(
        Choice::resolve(Some(8080), Some(1), |_| Err("missing")),
        Err("endpoint_changed")
    );
    assert_eq!(Choice::resolve(Some(0), None, lookup), Err("invalid_port"));
    for port in [None, Some(1), Some(8080), Some(u16::MAX)] {
        assert_eq!(
            Choice::resolve(port, None, |_| panic!()),
            Ok(Choice { port, named: None })
        );
    }
    let reused = Choice::resolve(Some(8080), Some(1), |_| Ok(("新入口".to_owned(), 8080))).unwrap();
    assert_ne!(reused, entry().choice);
    let saved = entry().choice;
    assert_eq!(saved.allow_launch(&reused, false), Err("endpoint_changed"));
    assert!(saved.allow_launch(&reused, true).is_ok());
    let inherit = Choice::resolve(None, None, lookup).unwrap();
    assert!(saved.allow_launch(&inherit, false).is_err());
    assert!(saved.allow_launch(&inherit, true).is_ok());
    assert_eq!(saved, entry().choice);
}

#[test]
fn daily_browser_siblings_and_replaced_processes_are_excluded() {
    let all = BTreeMap::from([(8, 12), (12, 20), (20, 5), (30, 5), (31, 30), (40, 999)]);
    let ours = sample::subtree(20, &all).unwrap();
    assert_eq!(ours, BTreeMap::from([(20, 5), (12, 20), (8, 12)]));
    let members = BTreeMap::from([(20, 10), (12, 11), (8, 12)]);
    assert!(sample::ordered(20, &ours, &members));
    assert!(sample::subtree(99, &all).is_err());
    let mut stale = members.clone();
    stale.insert(12, 15);
    assert!(!sample::ordered(20, &ours, &stale));
    let confirmation = ("fresh".to_owned(), members.clone());
    assert!(runtime::confirmed(&confirmation, "fresh", &members));
    assert!(!runtime::confirmed(&confirmation, "wrong", &members));
    assert!(!runtime::confirmed(&confirmation, "fresh", &stale));
    stale.remove(&12);
    assert!(!runtime::confirmed(&confirmation, "fresh", &stale));
}

#[test]
fn sharing_a_port_does_not_share_an_observation() {
    let members = BTreeMap::from([(11, 1), (12, 2)]);
    let established = MIB_TCP_STATE_ESTAB as u32;
    let local = Some(Ipv4Addr::LOCALHOST);
    assert!(sample::connected(
        &members,
        8080,
        12,
        established,
        8080,
        local
    ));
    assert!(!sample::connected(
        &members,
        8080,
        13,
        established,
        8080,
        local
    ));
    assert!(!sample::connected(
        &members,
        8080,
        12,
        established,
        8081,
        local
    ));
    assert!(!sample::connected(&members, 8080, 12, 0, 8080, local));
    assert!(!sample::connected(
        &members,
        8080,
        12,
        established,
        8080,
        Some(Ipv4Addr::new(127, 0, 0, 2))
    ));
}

#[test]
fn incomplete_or_unverified_observations_cannot_enable_exit_or_claim_a_route() {
    let row = serde_json::to_value(entry().view(true)).unwrap();
    assert_eq!(row["status"], "unverified");
    assert_eq!(row["endpointChanged"], true);
    assert_eq!(row["port"], 8080);
    for key in [
        "startedPort",
        "endToken",
        "observed",
        "processes",
        "cpuPercent",
        "privateWorkingSet",
    ] {
        assert_eq!(row.get(key), Some(&serde_json::Value::Null));
    }
    for key in ["path", "directory", "pid", "args", "members"] {
        assert!(row.get(key).is_none());
    }
    let one = Duration::from_secs(1);
    assert_eq!(sample::cpu_percent(0, 10_000_000, one, 4), Some(25.0));
    assert_eq!(sample::cpu_percent(1, 0, one, 4), None);
    assert_eq!(sample::cpu_percent(0, 10, one, 0), None);
    assert_eq!(sample::cpu_percent(0, 10, Duration::ZERO, 4), None);
}
