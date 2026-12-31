use super::*;
use tokio::time::sleep;

const LIMIT: Duration = Duration::from_secs(30);

fn single(svc: &Service) -> Option<Connected> {
    let state = svc.lock().unwrap();
    assert!(state.listener.is_some(), "listener stopped unexpectedly");
    assert!(state.clients.len() <= 1, "unexpected concurrent connection");
    state.list((false, false)).profiles.pop()
}

fn check_profile(connected: &Connected, tabs: bool, port: Option<u16>) {
    let profile = &connected.profile;
    assert!(profile.alias == "Reconnect QA", "unexpected profile");
    assert_eq!(profile.tabs_enabled, tabs, "unexpected permission scope");
    let snapshot = serde_json::to_value(profile).unwrap();
    let windows = snapshot["windows"].as_array().unwrap();
    assert!(!windows.is_empty(), "missing fixture window");
    assert_eq!(snapshot["organizer"].is_object(), tabs);
    let mut pages = windows.iter().flat_map(|w| w["tabs"].as_array().unwrap());
    if tabs {
        assert!(pages.clone().next().is_some(), "missing fixture tab");
        assert!(pages.all(|t| t["host"] == "127.0.0.1"), "unexpected page");
    } else {
        assert!(pages.next().is_none(), "window-only snapshot exposed tabs");
    }
    let proxy = &profile.proxy;
    if let Some(port) = port {
        assert!(
            proxy.control == "ours" && proxy.mode == "local" && proxy.port == Some(port),
            "expected this extension to control the fixture proxy"
        );
    } else {
        assert!(proxy.control == "available", "expected a fresh profile");
    }
}

fn readback(svc: &Service, before: &Connected, tabs: bool, port: Option<u16>) -> Connected {
    let after = single(svc).expect("disconnected during command");
    assert_eq!(
        after.session, before.session,
        "session changed during command"
    );
    assert!(after.profile.id == before.profile.id, "profile changed");
    check_profile(&after, tabs, port);
    after
}

async fn handshake(svc: &Service, tabs: bool, previous: Option<(&Connected, u16)>) -> Connected {
    let connected = timeout(LIMIT, async {
        loop {
            if let Some(connected) = single(svc) {
                break connected;
            }
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("timed out waiting for extension handshake");
    if let Some((first, _)) = previous {
        assert_ne!(connected.session, first.session, "session reused");
        assert!(connected.profile.id == first.profile.id, "wrong profile");
    }
    let port = previous.map(|(_, port)| port);
    check_profile(&connected, tabs, port);
    // Let the browser observe ready before the desktop can end this session.
    sleep(Duration::from_secs(1)).await;
    let refresh = Action::refresh(connected.session, connected.profile.revision);
    svc.execute(refresh, || true).await.expect("refresh failed");
    readback(svc, &connected, tabs, port)
}

pub(super) async fn verify() {
    let tabs = match std::env::var("LAPRASHIFT_CFT_RECONNECT").as_deref() {
        Ok("windows") => false,
        Ok("tabs") => true,
        _ => panic!("expected LAPRASHIFT_CFT_RECONNECT=windows or tabs"),
    };
    let port = std::env::var("LAPRASHIFT_CFT_PORT")
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|&p| p >= 1024)
        .expect("expected LAPRASHIFT_CFT_PORT in 1024..=65535");
    let exe = std::env::current_exe().unwrap();
    assert!(exe.file_name().unwrap() == "LapraShift.exe");
    let folder = exe.parent().unwrap();
    assert!(folder.parent() == Some(std::env::temp_dir().as_path()));
    let name = folder.file_name().unwrap().to_string_lossy();
    assert!(name.strip_prefix("LapraShift-soak-").is_some_and(|suffix| {
        suffix.len() == 6 && suffix.bytes().all(|c| c.is_ascii_alphanumeric())
    }));
    assert!(folder.join(registration::HOST).is_file());

    let svc = Service::default();
    svc.lock()
        .unwrap()
        .listen(
            Arc::downgrade(&svc.0),
            transport::name().unwrap(),
            registration::HOST.into(),
        )
        .unwrap();
    eprintln!("LINK ready");
    let first = handshake(&svc, tabs, None).await;
    let mut proxy = action(
        first.session,
        "setProxy",
        json!({"mode":"local","port":port}),
    );
    proxy.revision = first.profile.revision;
    svc.execute(proxy, || true).await.expect("setProxy failed");
    readback(&svc, &first, tabs, Some(port));
    eprintln!("LINK first");
    svc.lock().unwrap().disconnect(first.session);
    assert!(single(&svc).is_none(), "first session still online");

    let second = handshake(&svc, tabs, Some((&first, port))).await;
    eprintln!("LINK second");
    timeout(LIMIT, async {
        while let Some(online) = single(&svc) {
            assert_eq!(online.session, second.session, "unexpected third session");
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("timed out waiting for browser disconnect");
    svc.lock().unwrap().stop();
    eprintln!("LINK stopped");
}
