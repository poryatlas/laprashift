use super::*;

const OLD: &str =
    r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.6710.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";
const NEW: &str =
    r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.14179.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";

fn saved(path: &str, letter: char) -> Saved {
    Saved {
        key: letter.to_string().repeat(64),
        path: path.into(),
        port: Some(10808),
        endpoint: Some(1),
        skydive: false,
    }
}

fn fixture(entries: Vec<Saved>) -> Preferences {
    let keys = entries.iter().map(|s| s.key.clone()).collect::<Vec<_>>();
    Preferences {
        version: 3,
        entries,
        endpoints: vec![Endpoint {
            id: 1,
            name: "本机".into(),
            port: 10808,
        }],
        groups: vec![
            Group {
                id: 1,
                name: "全部".into(),
                keys: keys.iter().rev().cloned().collect(),
            },
            Group {
                id: 2,
                name: "工作".into(),
                keys: vec![keys[0].clone()],
            },
        ],
        resident: true,
    }
}

fn candidate() -> Checked {
    Checked {
        path: NEW.to_owned(),
        digest: [1; 32],
    }
}

#[test]
fn identical_previews_get_distinct_single_use_confirmations() {
    let mut session = launch::Session::default();
    let old = remember(&mut session, candidate()).unwrap();
    let current = remember(&mut session, candidate()).unwrap();
    assert_ne!(old.binding, current.binding);
    assert!(matches!(
        take_selection(&mut session, &old.binding),
        Err("saved_changed")
    ));
    let original = take_selection(&mut session, &current.binding).unwrap();
    assert_eq!(original.path, NEW);
    assert_eq!(original.digest, candidate().digest);
    assert!(matches!(
        take_selection(&mut session, &current.binding),
        Err("saved_changed")
    ));
}

#[test]
fn expired_and_discarded_selections_cannot_be_confirmed() {
    let mut session = launch::Session::default();
    let preview = remember(&mut session, candidate()).unwrap();
    session.relink.as_mut().unwrap().created -= std::time::Duration::from_secs(120);
    assert!(matches!(
        take_selection(&mut session, &preview.binding),
        Err("relink_expired")
    ));
    assert!(session.relink.is_none());
    let next = remember(&mut session, candidate()).unwrap();
    session.discard_plans();
    assert!(matches!(
        take_selection(&mut session, &next.binding),
        Err("saved_changed")
    ));
}

#[test]
fn detection_never_switches_t3_installations() {
    let path =
        PathBuf::from(std::env::var_os("ProgramFiles").unwrap()).join(r"t3code\T3 Code (Beta).exe");
    let saved = saved(path.to_str().unwrap(), 'a');
    let family = saved.family().unwrap();
    assert_eq!(family, Family::T3);
    assert_eq!(saved.detected_path(family).unwrap(), path);
}

#[test]
fn stable_family_requires_standard_location_and_no_automatic_rollback() {
    let old = Path::new(OLD);
    let current = Path::new(NEW);
    assert!(Family::Codex.accepts(old, current));
    assert!(!Family::Codex.accepts(current, old));
    for spoof in [
        NEW.replace("OpenAI.Codex", "Other.Codex"),
        NEW.replace("ChatGPT.exe", "codex.exe"),
        NEW.replace("x64__", "arm64__"),
        NEW.replace("2p2nqsd0c76g0", "other"),
        NEW.replace("WindowsApps", "Elsewhere"),
        NEW.replace("Program Files", "Other"),
        NEW.replace("14179", "abc"),
    ] {
        assert!(!Family::Codex.accepts(old, Path::new(&spoof)));
    }
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
    let older = local.join(r"Discord\app-1.0.9275\Discord.exe");
    let next = local.join(r"Discord\app-1.0.10000\Discord.exe");
    assert!(Family::Discord.accepts(&older, &next));
    assert!(!Family::Discord.accepts(&next, &older));
    assert!(!Family::Discord.accepts(
        &older,
        &local.join(r"DiscordCanary\app-1.0.10000\Discord.exe")
    ));
    assert_eq!(
        Family::classify(&local.join(r"Programs\t3code\T3 Code (Beta).exe")),
        Some(Family::T3)
    );
    assert_eq!(
        Family::classify(&local.join(r"Downloads\T3 Code (Beta).exe")),
        None
    );
}

#[test]
fn preserving_the_key_preserves_membership_route_and_secondary_entry() {
    let mut a = saved(OLD, 'a');
    a.skydive = true;
    let mut before = fixture(vec![a, saved(r"C:\Other\Example.exe", 'b')]);
    before.entries[1].port = None;
    before.entries[1].endpoint = None;
    let key = before.entries[0].key.clone();
    let mut prefs = before.clone();
    assert_eq!(
        apply(&mut prefs, &before, &key, candidate(), [2; 32]),
        Err("saved_changed")
    );
    assert_eq!(prefs, before);
    prefs.groups[0].keys.reverse();
    assert_eq!(
        apply(&mut prefs, &before, &key, candidate(), [1; 32]),
        Err("saved_changed")
    );
    prefs = before.clone();
    apply(&mut prefs, &before, &key, candidate(), [1; 32]).unwrap();
    before.entries[0].path = NEW.to_owned();
    assert_eq!(prefs, before);
    assert_eq!(
        Preferences::decode(&serde_json::to_vec(&prefs).unwrap()).unwrap(),
        before
    );
}

#[test]
fn duplicate_preferences_and_unknown_sources_are_never_silently_merged() {
    let a = saved(OLD, 'a');
    let b = saved(NEW, 'b');
    let dup = fixture(vec![a.clone(), b.clone()]);
    assert_eq!(source(&dup, &a.key).unwrap_err(), "upgrade_conflict");
    let mut prefs = fixture(vec![a]);
    assert_eq!(prefs.put(b), Err("upgrade_conflict"));
    assert_eq!(prefs.entries.len(), 1);
    assert_eq!(
        source(
            &fixture(vec![saved(r"C:\Temp\ChatGPT.exe", 'd')]),
            &"d".repeat(64)
        )
        .unwrap_err(),
        "relink_unsupported"
    );
}

#[test]
fn renamed_non_vendor_executable_cannot_be_manually_associated() {
    let prefs = fixture(vec![saved(OLD, 'a')]);
    let (item, family) = source(&prefs, &prefs.entries[0].key).unwrap();
    assert!(matches!(
        preview(&prefs, item, family, &std::env::current_exe().unwrap()),
        Err("relink_incompatible")
    ));
}

#[test]
#[ignore = "read-only: resolves three installed applications with synthetic pre-update preferences"]
fn installed_updates_preserve_routes_groups_and_protection() {
    let current_codex = codex::installed().unwrap();
    let old_codex = current_codex
        .ancestors()
        .nth(3)
        .unwrap()
        .join(r"OpenAI.Codex_26.1218.6710.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe");
    let old_discord = discord::installed()
        .unwrap()
        .ancestors()
        .nth(2)
        .unwrap()
        .join(r"app-1.0.9274\Discord.exe");
    let mut prefs = fixture(vec![
        saved(old_codex.to_str().unwrap(), 'a'),
        saved(old_discord.to_str().unwrap(), 'b'),
        saved(t3::installed().unwrap().to_str().unwrap(), 'c'),
    ]);
    let original = prefs.clone();
    for (index, family) in [Family::Codex, Family::Discord, Family::T3]
        .into_iter()
        .enumerate()
    {
        let before = prefs.clone();
        let item = &before.entries[index];
        let target = item.resolve().unwrap();
        assert_eq!(target.capability, family.capability());
        assert_ne!(target.binding().as_deref(), Some(item.key.as_str()));
        assert_eq!(target.preference_key().as_ref(), Some(&item.key));
        assert!(target.verify_for_launch().unwrap().is_some());
        assert!(same_path(&item.watch().unwrap().verify().unwrap(), &target.path).unwrap());
        let mut selected = Target::file(&family.installed().unwrap()).unwrap();
        associate(&mut selected, &prefs.entries).unwrap();
        let mut updated = Saved::from_target(&selected, item.port).unwrap();
        updated.endpoint = item.endpoint;
        assert_eq!(updated.key, item.key);
        if family == Family::Codex {
            assert!(target.launch_blocked_by_instance().unwrap());
            let mut secondary = item.clone();
            secondary.skydive = true;
            secondary.resolve().unwrap();
        }
        let chosen = preview(&before, item, family, &target.path).unwrap();
        let confirmed = preview(&before, item, family, &family.installed().unwrap()).unwrap();
        apply(&mut prefs, &before, &item.key, confirmed, chosen.digest).unwrap();
        assert_eq!(prefs.entries[index], updated);
        prefs.put(updated).unwrap();
        assert_eq!(prefs.groups, original.groups);
        assert_eq!(prefs.endpoints, original.endpoints);
        assert_eq!(prefs.entries.len(), 3);
        println!("{family:?}: trusted update, selection, saved path, monitor and groups verified without launch");
    }
    assert_eq!(
        Preferences::decode(&serde_json::to_vec(&prefs).unwrap()).unwrap(),
        prefs
    );
}
