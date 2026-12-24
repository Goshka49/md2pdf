//! Images of the web, only when the user asks for them.
//!
//! The document chooses the addresses. It must not learn anything about the
//! network of the user, nor block the program: see `Limits`, `is_public` and
//! `Http`. What is downloaded is kept in memory and given to Typst as the files
//! of a virtual folder: a document can show the same image many times.

use std::collections::BTreeMap;
use std::fmt;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use typst::foundations::Bytes;
use url::{Host, Url};

use ureq::config::Config;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{http::Uri, Agent, Proxy};

use crate::meta::{Metadata, Value};
use crate::Args;

/// Settings key, read in the storage folder only.
pub const KEY: &str = "remote-images";

/// Virtual folder of the images, for Typst.
const FOLDER: &str = "/@remote/";

/// Largest image, in bytes.
pub const MAX_SIZE: usize = 20 * 1024 * 1024;

/// What one document can ask for.
struct Limits {
    images: usize,
    /// Size of all the images.
    size: usize,
    /// Time of one image, redirects included, and of all of them.
    one: Duration,
    all: Duration,
    redirects: usize,
}

const LIMITS: Limits = Limits {
    images: 100,
    size: 100 * 1024 * 1024,
    one: Duration::from_secs(20),
    all: Duration::from_secs(60),
    redirects: 5,
};

/// Answer to a request.
pub struct Reply {
    pub status: u16,
    /// Where a redirect leads.
    pub location: Option<String>,
    pub body: Box<dyn Read>,
}

/// How a page is asked for: the real network, or a test.
pub trait Web: Send + Sync {
    /// Asks for one page, without following redirects. The whole answer has to
    /// be read within `time`.
    fn get(&self, url: &Url, time: Duration) -> Result<Reply, String>;
}

/// Servers that can be used.
#[derive(Debug, Clone, Default, PartialEq)]
enum Accepted {
    #[default]
    None,
    /// `example.org`, or `*.example.org` for all that is below.
    Hosts(Vec<String>),
    All,
}

impl Accepted {
    fn contains(&self, host: &str) -> bool {
        match self {
            Self::None => false,
            Self::All => true,
            Self::Hosts(hosts) => hosts.iter().any(|accepted| {
                match accepted.strip_prefix('*') {
                    // The dot stays: `badexample.org` is not below `example.org`.
                    Some(end) => host.len() > end.len() && host.ends_with(end),
                    None => host == accepted,
                }
            }),
        }
    }
}

/// What can be downloaded: nothing by default. There is one for each conversion
/// of a document, and its clones share the limits.
#[derive(Clone, Default)]
pub struct Options {
    accepted: Accepted,
    /// The real network if `None`.
    web: Option<Arc<dyn Web>>,
    used: Arc<Mutex<Used>>,
}

/// What a document has asked for so far.
#[derive(Default)]
struct Used {
    images: BTreeMap<String, Result<Image, String>>,
    size: usize,
    time: Duration,
}

/// Image that Typst can read.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    /// Its path for Typst.
    pub path: String,
    /// Size in pixels, if it is known.
    pub size: Option<(usize, usize)>,
}

/// What the content of a valid image tells.
#[derive(Debug, Clone, Copy)]
pub struct Checked {
    pub extension: &'static str,
    pub size: Option<(usize, usize)>,
}

/// Checks the content of an image.
pub type Check = fn(&Bytes) -> Result<Checked, &'static str>;

impl Options {
    /// Reads the command line, then the settings of the user.
    pub fn read(args: &Args, user_config: &mut Metadata, warnings: &mut Vec<String>) -> Self {
        let setting = read_setting(user_config.remove(KEY), warnings);
        let accepted = if args.remote_images {
            Accepted::All
        } else {
            setting
        };
        Self {
            accepted,
            ..Self::default()
        }
    }

    /// Accepts all the addresses, asked for with `web`: for the tests.
    pub fn with_web(web: Arc<dyn Web>) -> Self {
        Self {
            accepted: Accepted::All,
            web: Some(web),
            ..Self::default()
        }
    }

    /// Downloads an image, once for each address. The error tells the user why
    /// it is not there.
    pub fn image(&self, address: &str, check: Check) -> Result<Image, String> {
        let mut url = parse(address)?;
        if self.accepted == Accepted::None && url.scheme() == "https" {
            return Err("to accept it, add --remote-images".to_string());
        }
        // The server has no use for it.
        url.set_fragment(None);
        let mut used = lock(&self.used);
        if let Some(known) = used.images.get(url.as_str()) {
            return known.clone();
        }
        let image = self.find(&mut used, &url, check);
        if used.images.len() < LIMITS.images {
            used.images.insert(url.into(), image.clone());
        }
        image
    }

    /// Image that this document has not asked for yet.
    fn find(&self, used: &mut Used, url: &Url, check: Check) -> Result<Image, String> {
        if used.images.len() >= LIMITS.images {
            return Err(format!("more than {} remote images", LIMITS.images));
        }
        // Checked here too: another document of this run may accept more hosts.
        self.accept(url)?;
        let known = lock(&STORE).get(url.as_str());
        let (image, length) = match known {
            Some(known) => known?,
            None => {
                let time = LIMITS.one.min(LIMITS.all.saturating_sub(used.time));
                if time.is_zero() {
                    return Err("the remote images take too long".to_string());
                }
                let start = Instant::now();
                let data = self.download(url, time);
                used.time += start.elapsed();
                let found = data.map(Bytes::new).and_then(|data| {
                    let checked = check(&data)?;
                    Ok((data, checked))
                });
                lock(&STORE).add(url.as_str(), found)?
            }
        };
        used.size = used.size.saturating_add(length);
        if used.size > LIMITS.size {
            return Err("the remote images are too large".to_string());
        }
        Ok(image)
    }

    /// Whether a request can go to this address. The place of the server is
    /// checked later, when its name is resolved.
    fn accept(&self, url: &Url) -> Result<(), String> {
        if url.scheme() != "https" {
            return Err("only addresses in https:// are accepted".to_string());
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err("an address with a password is refused".to_string());
        }
        let host = url.host_str().unwrap_or_default();
        if !self.accepted.contains(host) {
            return Err(format!("{host} is not in the `{KEY}` setting"));
        }
        Ok(())
    }

    /// Follows the redirects, with the same rules at each step.
    fn download(&self, url: &Url, time: Duration) -> Result<Vec<u8>, String> {
        let web = match &self.web {
            Some(web) => &**web,
            None => Http::shared(),
        };
        let start = Instant::now();
        let mut url = url.clone();
        for _ in 0..=LIMITS.redirects {
            self.accept(&url)?;
            let left = time.saturating_sub(start.elapsed());
            if left.is_zero() {
                return Err(TOO_LONG.to_string());
            }
            let reply = web.get(&url, left)?;
            match (reply.status, reply.location) {
                (200, _) => return read_body(reply.body, start, time),
                (301 | 302 | 303 | 307 | 308, Some(location)) => {
                    url = url
                        .join(&location)
                        .map_err(|_| "redirect to an invalid address")?;
                }
                (status, _) => return Err(format!("the server answers {status}")),
            }
        }
        Err("too many redirects".to_string())
    }
}

const TOO_LONG: &str = "no complete answer in time";
const TOO_LARGE: &str = "image too large";

/// Reads a whole answer. The time is checked at each step: a server can send its
/// bytes one by one.
fn read_body(mut body: Box<dyn Read>, start: Instant, time: Duration) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    let mut part = vec![0; 64 * 1024];
    loop {
        let count = body.read(&mut part).map_err(|err| match err.kind() {
            std::io::ErrorKind::TimedOut => TOO_LONG.to_string(),
            _ => format!("the download stopped: {err}"),
        })?;
        if count == 0 {
            return Ok(data);
        }
        data.extend_from_slice(&part[..count]);
        if data.len() > MAX_SIZE {
            return Err(TOO_LARGE.to_string());
        }
        if start.elapsed() > time {
            return Err(TOO_LONG.to_string());
        }
    }
}

fn parse(address: &str) -> Result<Url, String> {
    /// Servers refuse longer ones.
    const MAX: usize = 8192;
    if address.len() > MAX {
        return Err("address too long".to_string());
    }
    Url::parse(address).map_err(|err| format!("invalid address: {err}"))
}

/// Value of the setting: `true`, `false` or a list of hosts.
fn read_setting(value: Option<Value>, warnings: &mut Vec<String>) -> Accepted {
    let values = match value {
        None | Some(Value::Null | Value::Bool(false)) => return Accepted::None,
        Some(Value::Bool(true)) => return Accepted::All,
        Some(Value::List(values)) => values,
        Some(value) => vec![value],
    };
    let mut hosts = Vec::new();
    for value in values {
        let host = match &value {
            Value::Text(text) => read_host(text),
            _ => None,
        };
        match host {
            Some(host) => hosts.push(host),
            None => warnings.push(format!(
                "{KEY}: `true`, `false` or a list of hosts such as `img.example.org` is expected"
            )),
        }
    }
    if hosts.is_empty() {
        Accepted::None
    } else {
        Accepted::Hosts(hosts)
    }
}

/// Name of a host as it is in the addresses, `None` if it is not one.
fn read_host(text: &str) -> Option<String> {
    let (start, name) = match text.trim().strip_prefix("*.") {
        Some(name) => ("*.", name),
        None => ("", text.trim()),
    };
    let host = Host::parse(name).ok().filter(|_| !name.contains('*'))?;
    Some(format!("{start}{host}"))
}

/// Images downloaded by this run of the program.
static STORE: Mutex<Store> = Mutex::new(Store::new());

struct Store {
    /// By address.
    images: BTreeMap<String, Stored>,
    /// Content of the images, by path for Typst.
    files: BTreeMap<String, Bytes>,
    /// Addresses that did not work, and when.
    failures: BTreeMap<String, (String, Instant)>,
    /// Number of the next file. A path always means the same content.
    next: usize,
}

struct Stored {
    image: Image,
    length: usize,
    /// Used since the last `trim`.
    recent: bool,
}

impl Store {
    const fn new() -> Self {
        Self {
            images: BTreeMap::new(),
            files: BTreeMap::new(),
            failures: BTreeMap::new(),
            next: 0,
        }
    }

    /// Image and its length, or its error.
    fn get(&mut self, address: &str) -> Option<Result<(Image, usize), String>> {
        if let Some((problem, _)) = self.failures.get(address) {
            return Some(Err(problem.clone()));
        }
        let stored = self.images.get_mut(address)?;
        stored.recent = true;
        Some(Ok((stored.image.clone(), stored.length)))
    }

    fn add(
        &mut self,
        address: &str,
        found: Result<(Bytes, Checked), String>,
    ) -> Result<(Image, usize), String> {
        let (data, checked) = found.inspect_err(|problem| {
            let failure = (problem.clone(), Instant::now());
            self.failures.insert(address.to_string(), failure);
        })?;
        let image = Image {
            path: format!("{FOLDER}{}.{}", self.next, checked.extension),
            size: checked.size,
        };
        let length = data.len();
        self.next += 1;
        self.files.insert(image.path.clone(), data);
        let stored = Stored {
            image: image.clone(),
            length,
            recent: true,
        };
        self.images.insert(address.to_string(), stored);
        Ok((image, length))
    }

    /// Forgets the failures older than `retry`, and the images no longer used if
    /// they take more than `max` bytes.
    fn trim(&mut self, max: usize, retry: Duration) {
        self.failures.retain(|_, (_, time)| time.elapsed() < retry);
        let total: usize = self.images.values().map(|stored| stored.length).sum();
        let files = &mut self.files;
        self.images.retain(|_, stored| {
            let kept = total <= max || stored.recent;
            if !kept {
                files.remove(&stored.image.path);
            }
            stored.recent = false;
            kept
        });
    }
}

/// Content of a downloaded image, from its path for Typst.
pub fn file(path: &str) -> Option<Bytes> {
    if !path.starts_with(FOLDER) {
        return None;
    }
    lock(&STORE).files.get(path).cloned()
}

/// Limits the memory used by the images. To be called between two documents:
/// the current one needs its files until the end.
pub fn trim() {
    /// With --watch, a server that did not answer is tried again after this time.
    const RETRY: Duration = Duration::from_secs(60);
    const MAX: usize = 200 * 1024 * 1024;
    lock(&STORE).trim(MAX, RETRY);
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether an address belongs to the public Internet. Everything else could be a
/// machine of the user, or of the company.
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let special = match a {
        0 | 10 | 127 => true,
        // Shared by the clients of a provider.
        100 => b & 0xc0 == 64,
        169 => b == 254,
        172 => b & 0xf0 == 16,
        192 => matches!((b, c), (168, _) | (0, 0) | (0, 2) | (88, 99)),
        // Tests of equipment, and documentation.
        198 => matches!((b, c), (18 | 19, _) | (51, 100)),
        203 => (b, c) == (0, 113),
        // Multicast, reserved and broadcast.
        224.. => true,
        _ => false,
    };
    !special
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let [a, b, c, d, e, f, g, h] = ip.segments();
    let v4 = || {
        let [g, h] = [g.to_be_bytes(), h.to_be_bytes()];
        Ipv4Addr::new(g[0], g[1], h[0], h[1])
    };
    match (a, b, c, d, e, f) {
        // IPv4 address written as an IPv6 one, or reached from an IPv6 network.
        (0, 0, 0, 0, 0, 0xffff) | (0x64, 0xff9b, 0, 0, 0, 0) => is_public_v4(v4()),
        // Protocols and tunnels, documentation.
        (0x2001, 0..=0x1ff | 0xdb8, ..) | (0x2002, ..) | (0x3fff, 0..=0xfff, ..) => false,
        // The only part given to public networks.
        (0x2000..=0x3fff, ..) => true,
        _ => false,
    }
}

/// Refusal of a private address, as an error of the client.
#[derive(Debug)]
struct Private;

impl fmt::Display for Private {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("the server is not on the public Internet")
    }
}

impl std::error::Error for Private {}

/// Finds the address of a server, and only gives the public ones. The connection
/// uses this very result: the name is not resolved a second time.
#[derive(Debug, Default)]
struct PublicOnly {
    names: DefaultResolver,
    /// The proxy of the user: it can be anywhere.
    proxy: Option<(String, u16)>,
}

impl Resolver for PublicOnly {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let found = self.names.resolve(uri, config, timeout)?;
        let is_proxy = self.proxy.as_ref().is_some_and(|(host, port)| {
            uri.host() == Some(host) && uri.port_u16().is_none_or(|p| p == *port)
        });
        if is_proxy {
            return Ok(found);
        }
        let mut public = self.empty();
        for address in found.iter().filter(|address| is_public(address.ip())) {
            public.push(*address);
        }
        if public.is_empty() {
            return Err(ureq::Error::Other(Box::new(Private)));
        }
        Ok(public)
    }
}

/// The real network.
struct Http {
    agent: Agent,
    proxy: Option<Proxy>,
}

impl Http {
    fn shared() -> &'static Self {
        static HTTP: OnceLock<Http> = OnceLock::new();
        HTTP.get_or_init(|| Self::new(Proxy::try_from_env(), true))
    }

    /// `https` is only false in the tests.
    fn new(proxy: Option<Proxy>, https: bool) -> Self {
        // Those of the system also hold the ones that a company adds. They cannot
        // be read on macOS without its development kit.
        let roots = if cfg!(target_os = "macos") {
            RootCerts::WebPki
        } else {
            RootCerts::PlatformVerifier
        };
        let tls = TlsConfig::builder()
            .root_certs(roots)
            .unversioned_rustls_crypto_provider(cryptography())
            .build();
        let config = Agent::config_builder()
            .https_only(https)
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .user_agent("md2pdf")
            .timeout_connect(Some(Duration::from_secs(10)))
            .tls_config(tls)
            .proxy(proxy.clone())
            .build();
        let resolver = PublicOnly {
            names: DefaultResolver::default(),
            proxy: proxy.as_ref().map(|p| (p.host().to_string(), p.port())),
        };
        Self {
            agent: Agent::with_parts(config, DefaultConnector::default(), resolver),
            proxy,
        }
    }
}

impl Web for Http {
    fn get(&self, url: &Url, time: Duration) -> Result<Reply, String> {
        if self.proxy.is_some() {
            check_before_proxy(url, resolve_names)?;
        }
        let answer = self
            .agent
            .get(url.as_str())
            .config()
            .timeout_global(Some(time))
            .build()
            .call()
            .map_err(|err| explain(&err))?;
        let location = answer.headers().get("location");
        Ok(Reply {
            status: answer.status().as_u16(),
            location: location.and_then(|l| Some(l.to_str().ok()?.to_string())),
            body: Box::new(answer.into_body().into_reader()),
        })
    }
}

fn explain(err: &ureq::Error) -> String {
    match err {
        ureq::Error::Timeout(_) => TOO_LONG.to_string(),
        ureq::Error::HostNotFound => "unknown server".to_string(),
        ureq::Error::Other(err) => err.to_string(),
        err => format!("the download failed: {err}"),
    }
}

/// A proxy resolves the names itself, and connects to what it wants. What can be
/// known here is still refused: private addresses, and names of the local
/// network, which only this side may know.
fn check_before_proxy(url: &Url, resolve: fn(String) -> Vec<IpAddr>) -> Result<(), String> {
    let public = match url.host() {
        Some(Host::Ipv4(ip)) => is_public_v4(ip),
        Some(Host::Ipv6(ip)) => is_public_v6(ip),
        Some(Host::Domain(name)) => {
            is_public_name(name) && resolve(name.to_string()).into_iter().all(is_public)
        }
        None => false,
    };
    if public {
        Ok(())
    } else {
        Err(Private.to_string())
    }
}

/// Whether a name can be the one of a public server.
fn is_public_name(name: &str) -> bool {
    const LOCAL: [&str; 7] = [
        "arpa",
        "home",
        "internal",
        "intranet",
        "lan",
        "local",
        "localhost",
    ];
    let name = name.trim_end_matches('.');
    name.rsplit_once('.')
        .is_some_and(|(_, end)| !LOCAL.contains(&end))
}

/// Addresses of a name, none if this machine cannot tell: behind a proxy, it
/// often only knows the names of the company.
fn resolve_names(name: String) -> Vec<IpAddr> {
    const TIME: Duration = Duration::from_secs(3);
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let found = (name, 443).to_socket_addrs();
        let _ = sender.send(found.map(|all| all.map(|a: SocketAddr| a.ip()).collect()));
    });
    match receiver.recv_timeout(TIME) {
        Ok(Ok(addresses)) => addresses,
        _ => Vec::new(),
    }
}

/// Cryptography of the downloads. The other choice of rustls is a large C library,
/// hard to build for all the systems of the releases. This one is deprecated only
/// because it has no post-quantum algorithm: those protect a secret for the years
/// to come, and an image of a public page is not one.
#[allow(deprecated)]
fn cryptography() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn only_public_addresses_are_accepted() {
        for ip in [
            "0.0.0.0",
            "10.1.2.3",
            "100.64.0.1",
            "100.127.255.255",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.1",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::7f00:1",
            "::ffff:127.0.0.1",
            "::ffff:192.168.0.1",
            "64:ff9b::10.0.0.1",
            "64:ff9b:1::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
            "2001::1",
            "2001:db8::1",
            "2002:7f00:1::1",
            "3fff::1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "1.1.1.1",
            "100.63.0.1",
            "100.128.0.1",
            "172.15.0.1",
            "172.32.0.1",
            "185.199.108.133",
            "::ffff:1.1.1.1",
            "64:ff9b::1.1.1.1",
            "2606:4700::1111",
            "2a00:1450::1",
        ] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn hosts_of_the_setting() {
        let read = |value| {
            let mut warnings = Vec::new();
            (read_setting(value, &mut warnings), warnings.len())
        };
        let text = |t: &str| Value::Text(t.to_string());
        assert_eq!(read(None), (Accepted::None, 0));
        assert_eq!(read(Some(Value::Bool(false))), (Accepted::None, 0));
        assert_eq!(read(Some(Value::Bool(true))), (Accepted::All, 0));
        for wrong in ["https://a.org/", "a.org/b", "", "*", "a.*.org"] {
            assert_eq!(read(Some(text(wrong))), (Accepted::None, 1), "{wrong}");
        }
        let list = Value::List(vec![text("A.org"), text("*.b.org"), Value::Bool(true)]);
        let (hosts, warnings) = read(Some(list));
        assert_eq!(warnings, 1);
        for accepted in ["a.org", "x.b.org", "x.y.b.org"] {
            assert!(hosts.contains(accepted), "{accepted}");
        }
        for refused in ["x.a.org", "b.org", "ab.org", ".b.org", "a.org.evil.com"] {
            assert!(!hosts.contains(refused), "{refused}");
        }
    }

    #[test]
    fn a_proxy_is_not_asked_for_local_servers() {
        let check = |address: &str, resolve| {
            check_before_proxy(&Url::parse(address).unwrap(), resolve).is_ok()
        };
        for address in [
            "https://127.0.0.1/",
            // Other ways to write the same address.
            "https://2130706433/",
            "https://0x7f.1/",
            "https://[::1]/",
            "https://[::ffff:10.0.0.1]/",
            "https://localhost/",
            "https://a.localhost/",
            "https://printer/",
            "https://nas.local./",
            "https://metadata.google.internal/",
        ] {
            assert!(!check(address, |_| Vec::new()), "{address}");
        }
        assert!(check("https://a.example.org/", |_| Vec::new()));
        let private = |_| vec!["10.0.0.1".parse().unwrap()];
        assert!(!check("https://wiki.example.org/", private));
        let public = |_| vec!["1.1.1.1".parse().unwrap()];
        assert!(check("https://a.example.org/", public));
    }

    /// The real client does not connect to this machine.
    #[test]
    fn a_local_server_is_never_reached() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        server.set_nonblocking(true).unwrap();
        let port = server.local_addr().unwrap().port();
        let http = Http::new(None, true);
        for host in ["127.0.0.1", "localhost", "[::ffff:127.0.0.1]"] {
            let url = Url::parse(&format!("https://{host}:{port}/")).unwrap();
            let answer = http.get(&url, Duration::from_secs(20));
            assert_eq!(answer.err().as_deref(), Some(&*Private.to_string()));
        }
        assert!(server.accept().is_err(), "a connection was made");
        let url = Url::parse("http://1.1.1.1/").unwrap();
        assert!(http.get(&url, Duration::from_secs(20)).is_err());
    }

    /// The request tells nothing. A proxy lets the test see it.
    #[test]
    fn the_request_is_neutral() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(20)))
                .unwrap();
            let mut asked = Vec::new();
            let mut byte = [0];
            while !asked.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() > 0 {
                asked.push(byte[0]);
            }
            stream
                .write_all(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n")
                .unwrap();
            String::from_utf8(asked).unwrap()
        });
        let proxy = Proxy::new(&format!("http://127.0.0.1:{port}")).unwrap();
        let http = Http::new(Some(proxy), true);
        // An address, so that no name is resolved.
        let url = Url::parse("https://1.1.1.1/a.png").unwrap();
        assert!(http.get(&url, Duration::from_secs(20)).is_err());
        let asked = thread.join().unwrap().to_lowercase();
        assert!(asked.starts_with("connect 1.1.1.1:443 "), "{asked}");
        for header in ["cookie", "referer", "a.png", "authorization"] {
            assert!(!asked.contains(header), "{asked}");
        }
    }

    #[test]
    fn unused_images_are_forgotten_when_they_take_too_much() {
        let mut store = Store::new();
        let checked = Checked {
            extension: "png",
            size: None,
        };
        for address in ["a", "b"] {
            let data = Bytes::new(vec![0; 10]);
            store.add(address, Ok((data, checked))).unwrap();
        }
        assert!(store.add("c", Err("no".to_string())).is_err());
        assert!(matches!(store.get("c"), Some(Err(_))));
        store.trim(20, Duration::from_secs(60));
        assert!(store.get("a").is_some() && store.get("c").is_some());
        // Only `a` was used since then.
        store.trim(15, Duration::ZERO);
        assert!(store.get("a").is_some());
        assert!(store.get("b").is_none() && store.get("c").is_none());
        assert_eq!(store.files.len(), 1);
    }
}
