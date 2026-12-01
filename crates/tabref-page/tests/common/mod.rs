#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tabref_cdp::{
    CdpConnection, LaunchOptions, LaunchedBrowser, PageSession, attach_to_target, connect,
    create_background_tab, launch_chrome, navigate,
};
use tabref_core::{AccessibilityNode, Deadline};
use tabref_page::mirror::{Dump, Mirror, MirrorEvent, MirrorEventKind, Node, NodeId, Record};
use tabref_page::{ElementToken, WebSnapshot};

/// Whether live tests run: they need a real Chrome, so they are opt-in.
pub fn live() -> bool {
    let on = std::env::var_os("TABREF_LIVE").is_some_and(|value| value == "1");
    if !on {
        eprintln!("skipped: set TABREF_LIVE=1 to run live Chrome tests");
    }
    on
}

/// A headless Chrome with a throwaway profile, killed with its whole
/// process group when dropped.
pub struct Chrome {
    pub browser: LaunchedBrowser,
}

impl Drop for Chrome {
    fn drop(&mut self) {
        kill_group(self.browser.pid);
        let _ = std::fs::remove_dir_all(&self.browser.profile_dir);
    }
}

#[cfg(unix)]
fn kill_group(pid: u32) {
    let _ = std::process::Command::new("kill")
        .args(["-KILL", &format!("-{pid}")])
        .status();
}

#[cfg(windows)]
fn kill_group(pid: u32) {
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .status();
}

/// Starts headless Chrome with every site in its own process, so a
/// cross-site iframe is always an out-of-process frame.
pub fn launch() -> Chrome {
    let mut extra_args = vec!["--site-per-process".to_owned()];
    if let Ok(args) = std::env::var("TABREF_CHROME_ARGS") {
        extra_args.extend(args.split_whitespace().map(str::to_owned));
    }
    let options = LaunchOptions {
        extra_args,
        ..LaunchOptions::default()
    };
    Chrome {
        browser: launch_chrome(&options, Deadline::after(30_000).unwrap()).unwrap(),
    }
}

pub fn deadline() -> Deadline {
    Deadline::after(15_000).unwrap()
}

pub fn connect_to(chrome: &Chrome) -> CdpConnection {
    connect(&chrome.browser.endpoint().unwrap(), deadline()).unwrap()
}

pub fn open_tab(connection: &mut CdpConnection, url: &str) -> PageSession {
    let target_id = create_background_tab(connection, "about:blank", deadline()).unwrap();
    let session = attach_to_target(connection, &target_id, deadline()).unwrap();
    navigate(connection, &session, url, deadline()).unwrap();
    session
}

pub fn eval(connection: &mut CdpConnection, session: &str, expression: &str) -> Value {
    let mut reply = connection
        .call(
            "Runtime.evaluate",
            json!({ "expression": expression, "returnByValue": true }),
            Some(session),
            deadline(),
        )
        .unwrap();
    assert!(reply["exceptionDetails"].is_null(), "{reply}");
    reply["result"]["value"].take()
}

pub fn pump_until(
    mirror: &mut Mirror,
    connection: &mut CdpConnection,
    ready: impl Fn(&[MirrorEvent]) -> bool,
) -> Vec<MirrorEvent> {
    let by = deadline();
    let mut events = Vec::new();
    loop {
        events.extend(mirror.pump(connection, by).unwrap());
        if ready(&events) {
            return events;
        }
        assert!(
            !by.is_expired(),
            "mirror did not reach expected state: {events:?}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

const FRAME: &str =
    "<title>Frame</title><button>Frame control</button><main id=mut><b>keep</b><p>old</p></main>";
const MUTATE: &str = r#"host => {
    const keep = host.querySelector('b');
    const text = host.querySelector('p').firstChild;
    for (let i = 0; i < 42; i++) {
        const node = document.createElement('i');
        node.append(document.createTextNode('new'));
        host.append(node);
        node.setAttribute('data-step', i);
        text.data = String(i);
        host.insertBefore(node, keep);
        keep.toggleAttribute('data-alternate');
        if (i % 2 === 0) node.remove();
    }
}"#;

pub fn frames_fixture() -> u16 {
    let cross = serve(&[("/cross", FRAME)]);
    let page = format!(
        r#"<!doctype html><title>Outer</title><button>Outer</button>
        <main id=mut><b>keep</b><p>old</p></main><div id=host></div>
        <iframe title=Local src="/same"></iframe>
        <iframe title=Remote src="http://localhost:{cross}/cross"></iframe>
        <script>
        document.querySelector('#host').attachShadow({{mode:'open'}}).append(document.querySelector('#mut').cloneNode(true));
        </script>"#
    );
    serve(&[("/", &page), ("/same", FRAME)])
}

pub fn assert_replays_frames(port: u16) {
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let page = open_tab(&mut connection, &format!("http://127.0.0.1:{port}/"));
    let mut mirror = Mirror::install(&mut connection, &page, deadline()).unwrap();
    let startup = mirror.pump(&mut connection, deadline()).unwrap();
    let mut dumps = BTreeMap::new();
    let worlds: Vec<_> = mirror.frames().cloned().collect();
    assert_eq!(worlds.len(), 3, "{startup:?}");
    for world in &worlds {
        let dump = mirror
            .dump(&mut connection, &world.frame_id, None, deadline())
            .unwrap();
        assert_eq!(
            dump.nodes.iter().any(|node| node.shadow.is_some()),
            world.frame_id == page.target_id
        );
        dumps.insert(world.frame_id.clone(), (Replay::from_dump(&dump), dump));
    }
    for world in &worlds {
        let url = &dumps[&world.frame_id].1.url;
        if url.ends_with("/same") {
            eval(
                &mut connection,
                &page.session_id,
                &format!(
                    "({MUTATE})(document.querySelector('iframe').contentDocument.querySelector('#mut'))"
                ),
            );
        } else {
            eval(
                &mut connection,
                &world.session_id,
                &format!("({MUTATE})(document.querySelector('#mut'))"),
            );
            if world.frame_id == page.target_id {
                eval(
                    &mut connection,
                    &world.session_id,
                    &format!(
                        "({MUTATE})(document.querySelector('#host').shadowRoot.querySelector('#mut'))"
                    ),
                );
            }
        }
    }
    let mut flushes = BTreeMap::new();
    for world in worlds {
        let frame = world.frame_id;
        let seq = mirror.flush(&mut connection, &frame, deadline()).unwrap();
        flushes.insert(frame, seq);
    }
    let events = mirror.pump(&mut connection, deadline()).unwrap();
    let mut last = BTreeMap::new();
    let mut records = 0;
    for event in events {
        let Some((replay, dump)) = dumps.get_mut(&event.frame_id) else {
            continue;
        };
        match event.kind {
            MirrorEventKind::Batch(batch) if batch.seq > dump.seq => {
                assert_eq!(
                    batch.seq,
                    last.insert(event.frame_id, batch.seq).unwrap_or(dump.seq) + 1
                );
                for record in &batch.records {
                    replay.apply(record);
                }
                records += batch.records.len();
            }
            MirrorEventKind::Resync(resync) => panic!("unexpected resync: {resync:?}"),
            _ => {}
        }
    }
    assert_eq!(
        last, flushes,
        "flush reply preceded queued binding deliveries"
    );
    assert!(records >= 1_000, "{records}");
    for (frame, (replay, old)) in dumps {
        let fresh = mirror
            .dump(&mut connection, &frame, None, deadline())
            .unwrap();
        replay.assert_matches(&fresh);
        let button_id = |dump: &Dump| {
            dump.nodes
                .iter()
                .find(|node| node.tag.as_deref() == Some("button"))
                .unwrap()
                .id
        };
        assert_eq!(button_id(&fresh), button_id(&old));
    }
}

pub struct Replay {
    pub roots: Vec<NodeId>,
    pub nodes: BTreeMap<NodeId, Node>,
}

impl Replay {
    pub fn from_dump(dump: &Dump) -> Self {
        Self {
            roots: dump.roots.clone(),
            nodes: dump
                .nodes
                .iter()
                .map(|node| (node.id, node.clone()))
                .collect(),
        }
    }

    pub fn apply(&mut self, record: &Record) {
        match record {
            Record::Children {
                target,
                added,
                removed,
                prev,
            } => {
                for subtree in added {
                    for node in &subtree.nodes {
                        self.nodes.insert(node.id, node.clone());
                    }
                }
                let (light, shadow): (Vec<_>, Vec<_>) = added
                    .iter()
                    .map(|tree| tree.root)
                    .partition(|id| self.nodes[id].k != tabref_page::mirror::NodeKind::Shadow);
                let kids = if *target == 0 {
                    &mut self.roots
                } else {
                    let node = self.nodes.get_mut(target).expect("known parent");
                    if let Some(id) = shadow.first() {
                        node.shadow = Some(*id);
                    }
                    &mut node.kids
                };
                kids.retain(|id| !removed.contains(id));
                let offset = prev.map_or(0, |id| {
                    kids.iter()
                        .position(|kid| *kid == id)
                        .expect("known previous sibling")
                        + 1
                });
                kids.splice(offset..offset, light);
            }
            Record::Attr { id, name, value } => {
                let attrs = &mut self.nodes.get_mut(id).expect("known element").attrs;
                if let Some(value) = value {
                    attrs.insert(name.clone(), value.clone());
                } else {
                    attrs.remove(name);
                }
            }
            Record::Text { id, text } => {
                self.nodes.get_mut(id).expect("known text").text = Some(text.clone())
            }
            Record::Prop { id, properties } => {
                self.nodes.get_mut(id).expect("known control").properties = properties.clone()
            }
        }
    }

    pub fn assert_matches(&self, dump: &Dump) {
        assert_eq!(self.roots, dump.roots);
        assert_eq!(
            self.reached(),
            dump.nodes.iter().map(|node| (node.id, node)).collect()
        );
    }

    pub fn reached(&self) -> BTreeMap<NodeId, &Node> {
        let mut stack = self.roots.clone();
        let mut reached = BTreeMap::new();
        while let Some(id) = stack.pop() {
            let node = &self.nodes[&id];
            assert!(reached.insert(id, node).is_none(), "duplicate node {id}");
            stack.extend(&node.kids);
            stack.extend(node.shadow);
        }
        reached
    }
}

/// Serves each `(path, html)` on a loopback port and returns the port. A
/// path not listed is a 404. Each connection gets its own thread.
pub fn serve(pages: &[(&str, &str)]) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let pages: Arc<HashMap<String, String>> = Arc::new(
        pages
            .iter()
            .map(|(path, html)| ((*path).to_owned(), (*html).to_owned()))
            .collect(),
    );
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let pages = Arc::clone(&pages);
            std::thread::spawn(move || answer(stream, &pages));
        }
    });
    port
}

fn answer(mut stream: TcpStream, pages: &HashMap<String, String>) {
    let mut request = Vec::new();
    let mut chunk = [0_u8; 1024];
    while !request.windows(4).any(|window| window == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(read) => request.extend_from_slice(&chunk[..read]),
        }
    }
    let head = String::from_utf8_lossy(&request);
    let path = head
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/")
        .to_owned();
    let (status, body) = match pages.get(&path) {
        Some(html) => ("200 OK", html.clone()),
        None => (
            "404 Not Found",
            "<!doctype html><title>404</title>".to_owned(),
        ),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
}

/// The node of `role` named `name`, with its element token.
pub fn find<'a>(
    snapshot: &'a WebSnapshot,
    role: &str,
    name: &str,
) -> (&'a AccessibilityNode, ElementToken) {
    let (node, origin) = snapshot
        .preorder()
        .into_iter()
        .find(|(node, _)| node.role == role && node.display_name() == Some(name))
        .unwrap_or_else(|| panic!("no {role} named {name}: {:#?}", snapshot.tree));
    (node, origin.unwrap().element_token())
}
