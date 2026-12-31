//! Two simultaneous profiles at the same synthetic origin. Withhold the HTTP
//! responses to observe both process trees, then let --dump-dom exit normally.
use super::*;
use crate::chrome_env::Entry;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::thread::sleep;

pub(super) struct Site(TcpListener);

impl Site {
    pub(super) fn new() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        Self(listener)
    }

    pub(super) fn port(&self) -> u16 {
        self.0.local_addr().unwrap().port()
    }

    // Consume a bounded request header. Close CONNECTs, preconnects and
    // unrelated traffic without ever looking up a host or forwarding data.
    pub(super) fn receive(&self) -> Option<(String, TcpStream)> {
        let (stream, _) = match self.0.accept() {
            Ok(pair) => pair,
            Err(e) if e.kind() == ErrorKind::WouldBlock => return None,
            Err(e) => panic!("local fixture listener failed: {e}"),
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let mut headers = BufReader::new((&stream).take(16384)).lines();
        let line = headers.next()?.ok()?;
        let target = line.strip_prefix("GET ")?.split_once(' ')?.0;
        if !target.contains("/fixture/") {
            return None;
        }
        assert!(headers.any(|line| line.is_ok_and(|s| s.is_empty())));
        Some((target.to_owned(), stream))
    }

    fn poll(&self, expected: Option<&str>) -> Option<TcpStream> {
        let (target, stream) = self.receive()?;
        assert_eq!(
            Some(target.as_str()),
            expected,
            "wrong listener or direct fallback"
        );
        Some(stream)
    }

    fn request(&self, expected: &str) -> TcpStream {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(stream) = self.poll(Some(expected)) {
                return stream;
            }
            assert!(Instant::now() < deadline, "missing {expected}");
            sleep(Duration::from_millis(20));
        }
    }
}

pub(super) fn reply(mut stream: TcpStream, mime: &str, body: &str) {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nCache-Control: no-store\r\n\
         Connection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
}

pub(super) fn manual(port: Option<u16>) -> Choice {
    Choice::resolve(port, None, |_| unreachable!()).unwrap()
}

pub(super) struct Browser {
    pub(super) running: Running,
    pub(super) profile: Profile,
    output: PathBuf,
}

impl Browser {
    fn visit(
        executable: &Path,
        repo: &Repository,
        entry: &Entry,
        url: &str,
        once: Option<Choice>,
    ) -> Self {
        Self::visit_with_flags(executable, repo, entry, url, once, &[])
    }

    pub(super) fn visit_with_flags(
        executable: &Path,
        repo: &Repository,
        entry: &Entry,
        url: &str,
        once: Option<Choice>,
        flags: &[&str],
    ) -> Self {
        let choice = once.as_ref().unwrap_or(&entry.choice);
        entry.choice.allow_launch(choice, once.is_some()).unwrap();
        let profile = repo.profile(entry).unwrap();
        let _writable = profile.writable().unwrap();
        assert_eq!(idle(&profile.path), Ok(true));
        let output = profile.path.parent().unwrap().join(unique_id().unwrap());
        let args = arguments(&profile.path, Route::from_port(choice.port).unwrap()).unwrap();
        let mut command = Command::new(executable);
        if choice.port.is_none() {
            // Direct positive control only. Never inherit the machine proxy.
            command.arg("--no-proxy-server");
        }
        let child = command
            .current_dir(executable.parent().unwrap())
            .args(args)
            .args(flags)
            .args([
                "--headless=new",
                "--dump-dom",
                "--disable-background-mode",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-extensions",
                "--disable-sync",
                "--no-default-browser-check",
                "--host-resolver-rules=MAP route.test 127.0.0.1, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
                url,
            ])
            .stdin(Stdio::null())
            .stdout(File::create_new(&output).unwrap())
            .stderr(Stdio::null())
            .spawn()
            .expect("test fixture launch failed");
        Self {
            running: Running {
                child,
                path: executable.to_owned(),
                directory: profile.identity,
                port: choice.port,
                baseline: None,
                confirmation: None,
            },
            profile,
            output,
        }
    }

    fn sample(&mut self, entry: &Entry, other: &Self) -> (String, Members) {
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            let mut view = entry.view(false);
            if self.running.observe(&self.profile, &mut view).is_ok()
                && view.processes.is_some_and(|n| n > 1)
                && view.private_working_set.is_some_and(|n| n > 0)
                && view.cpu_percent.is_some()
                && view.observed == Some(true)
            {
                assert_eq!(view.status, "running");
                assert_eq!(view.port, entry.choice.port);
                assert_eq!(view.started_port, self.running.port);
                assert_eq!(self.running.verify(&other.profile), Err(CHANGED));
                let group = Group::capture(self.running.child.id(), &self.running.path).unwrap();
                assert_eq!(group.observed(other.running.port.unwrap()), Some(false));
                group.check().unwrap();
                let confirmation = self.running.confirmation.clone().unwrap();
                assert_eq!(Some(&confirmation.0), view.end_token.as_ref());
                assert_eq!(confirmation.1, group.members);
                return confirmation;
            }
            assert!(
                Instant::now() < deadline,
                "missing sample for {}",
                entry.name
            );
            sleep(Duration::from_millis(350));
        }
    }

    pub(super) fn finish(&mut self, mut check: impl FnMut()) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            check();
            if let Some(status) = self.running.child.try_wait().unwrap() {
                assert!(status.success(), "test browser exited with {status}");
                assert_eq!(idle(&self.profile.path), Ok(true));
                return fs::read_to_string(&self.output).unwrap();
            }
            assert!(Instant::now() < deadline, "test browser did not exit");
            sleep(Duration::from_millis(20));
        }
    }

    fn respond(&mut self, stream: TcpStream, account: &str, write: bool) {
        let set = if write {
            format!("localStorage.setItem('account','{account}');")
        } else {
            String::new()
        };
        let body = format!(
            "<link rel=icon href=data:,><body><script>{set}document.body.textContent=\
             'account-'+localStorage.getItem('account')</script></body>"
        );
        reply(stream, "text/html", &body);
        let dom = self.finish(|| {});
        assert!(dom.contains(&format!("<body>account-{account}</body>")));
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        // Failure cleanup only. Never reopen a PID or terminate by image name.
        if matches!(self.running.child.try_wait(), Ok(None)) && self.running.child.kill().is_ok() {
            let _ = self.running.child.wait();
        }
    }
}

pub(super) fn exercise(executable: &Path) {
    let scratch = Scratch::new();
    let first = Site::new();
    let second = Site::new();
    // The second listener also serves as the reachable origin. A direct
    // request has path form, a proxy request must have absolute URL form.
    let origin = format!("http://route.test:{}", second.port());
    let mut repo = Repository::open(&scratch.path).unwrap();
    for (name, site) in [("A", &first), ("B", &second)] {
        assert_eq!(probe::check(site.port()), Ok(true));
        repo.save(None, name.into(), manual(Some(site.port())))
            .unwrap();
    }
    let [a, b] = repo.entries() else {
        unreachable!()
    };
    let (a, b) = (a.clone(), b.clone());
    assert_ne!(a.directory, b.directory);
    drop(repo);

    for (mode, left, right) in [("write", &first, &second), ("read", &second, &first)] {
        let mut repo = Repository::open(&scratch.path).unwrap();
        let a_entry = repo.entry(&a.id).unwrap();
        let b_entry = repo.entry(&b.id).unwrap();
        assert_eq!(a_entry.directory, a.directory);
        assert_eq!(b_entry.directory, b.directory);
        assert_eq!(a_entry.choice.port, Some(left.port()));
        assert_eq!(b_entry.choice.port, Some(right.port()));
        let a_url = format!("{origin}/fixture/{mode}/A");
        let b_url = format!("{origin}/fixture/{mode}/B");
        let mut one = Browser::visit(executable, &repo, a_entry, &a_url, None);
        let mut two = Browser::visit(executable, &repo, b_entry, &b_url, None);
        let a_request = left.request(&a_url);
        let b_request = right.request(&b_url);
        let (a_token, a_members) = one.sample(a_entry, &two);
        let (b_token, b_members) = two.sample(b_entry, &one);
        assert_ne!(a_token, b_token);
        assert!(a_members.keys().all(|pid| !b_members.contains_key(pid)));
        assert_eq!(
            one.running
                .end(&one.profile, &b_token, false, || unreachable!()),
            Err(CHANGED)
        );
        if mode == "write" {
            // Save next-launch ports while the two old routes are still live.
            for (entry, browser, choice) in [(&a, &mut one, &b.choice), (&b, &mut two, &a.choice)] {
                repo.save(Some(&entry.id), entry.name.clone(), choice.clone())
                    .unwrap();
                browser.running.invalidate_confirmation();
            }
            let (fresh, _) = one.sample(repo.entry(&a.id).unwrap(), &two);
            assert_ne!(a_token, fresh);
            let (fresh, _) = two.sample(repo.entry(&b.id).unwrap(), &one);
            assert_ne!(b_token, fresh);
        }
        one.respond(a_request, "A", mode == "write");
        two.running.verify(&two.profile).unwrap();
        two.respond(b_request, "B", mode == "write");
    }

    let repo = Repository::open(&scratch.path).unwrap();
    let entry = repo.entry(&a.id).unwrap();
    let direct = || {
        let path = "/fixture/direct/A";
        let url = format!("{origin}{path}");
        let mut browser = Browser::visit(executable, &repo, entry, &url, Some(manual(None)));
        browser.respond(second.request(path), "A", false);
    };
    direct();
    // Reserve a non-listening client port. Both known proxies and the direct
    // origin are live, so any fallback can be detected by the listeners.
    let client = TcpStream::connect(first.0.local_addr().unwrap()).unwrap();
    let offline_port = client.local_addr().unwrap().port();
    assert_eq!(probe::check(offline_port), Ok(false));
    let mut offline = Browser::visit(
        executable,
        &repo,
        entry,
        &format!("{origin}/fixture/offline/A"),
        Some(manual(Some(offline_port))),
    );
    let dom = offline.finish(|| {
        assert!(first.poll(None).is_none());
        assert!(second.poll(None).is_none());
    });
    assert!(dom.trim().is_empty() || dom.contains("ERR_PROXY_CONNECTION_FAILED"));
    direct();
}
