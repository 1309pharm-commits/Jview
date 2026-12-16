//! Where every HTTP agent of the app is built, with the proxy setting and the lookup of names in
//! it (`layout_tests` lets no other module build one).
//!
//! A long-lived `ureq::Agent` keeps the proxy it
//! was built with, so one held in a struct or a static would ignore a change in Settings;
//! this one is rebuilt, with its own options, the first time it is asked for after a change, and
//! hands out the agent that suits the request's host.
//!
//! Its agents never follow redirects themselves: `ureq` decides again for every hop whether to use
//! the proxy, but only by the spelling of the host, so a redirect to a private address would still
//! go to the proxy. A request that wants redirects uses [`FollowingAgent::get_following`], which
//! picks the agent again for each hop.

use super::{current, dns};
use degenview_market_core::lock::lock;
use std::sync::Mutex;
use ureq::config::ConfigBuilder;
use ureq::http::{Response, Uri};
use ureq::typestate::AgentScope;
use ureq::unversioned::resolver::Resolver;
use ureq::unversioned::transport::DefaultConnector;

/// Redirects a GET follows by hand, as `ureq`'s own limit.
const MAX_REDIRECTS: usize = 5;

type Configure = Box<dyn Fn(ConfigBuilder<AgentScope>) -> ConfigBuilder<AgentScope> + Send + Sync>;

/// An agent for requests to `url` and no other host: through the proxy in force unless it skips
/// that host, with the app's lookup of names. `configure` sets its own options. Called on a worker
/// about to connect, so it may read the system's proxy first.
pub(in crate::service) fn for_url(
    url: &str,
    configure: impl FnOnce(ConfigBuilder<AgentScope>) -> ConfigBuilder<AgentScope>,
) -> ureq::Agent {
    let proxy = current::route_for_url(url).map(|resolved| resolved.proxy);
    let config = configure(ureq::Agent::config_builder().proxy(proxy)).build();
    assemble(config, dns::AppResolver)
}

/// The agent that talks to the DNS server over HTTPS, which cannot look its own name up there.
pub(super) fn for_dns_server(url: &str, resolver: impl Resolver) -> ureq::Agent {
    let proxy = current::route_for_url(url).map(|resolved| resolved.proxy);
    let config = ureq::Agent::config_builder()
        .proxy(proxy)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .https_only(true)
        .build();
    assemble(config, resolver)
}

fn assemble(config: ureq::config::Config, resolver: impl Resolver) -> ureq::Agent {
    ureq::Agent::with_parts(config, DefaultConnector::default(), resolver)
}

/// The two agents for one generation of the network settings: for hosts that go through the proxy, and for hosts
/// that skip it. `ureq` can only skip by the spelling of a host, so the choice is made here,
/// per request, with the exact rules (`current::route`).
struct Built {
    generation: u64,
    proxied: ureq::Agent,
    direct: ureq::Agent,
}

pub struct FollowingAgent {
    configure: Configure,
    cached: Mutex<Option<Built>>,
}

impl FollowingAgent {
    /// `configure` sets the agent's own options (timeouts, redirects); the proxy is added here.
    pub fn new(
        configure: impl Fn(ConfigBuilder<AgentScope>) -> ConfigBuilder<AgentScope>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            configure: Box::new(configure),
            cached: Mutex::new(None),
        }
    }

    /// The agent for a request to `url`, for the proxy now in force. Cloning an agent shares its
    /// connection pool. Called on a worker about to connect, so it may refresh the system's proxy
    /// first (`current::refresh_if_stale`).
    pub fn get_for(&self, url: &str) -> ureq::Agent {
        current::refresh_if_stale();
        let snapshot = current::snapshot();
        let direct = snapshot.proxy.as_ref().is_some_and(|resolved| {
            current::host_of(url).is_some_and(|host| resolved.skips(&host))
        });
        let mut cached = lock(&self.cached);
        if cached
            .as_ref()
            .is_none_or(|built| built.generation != snapshot.generation)
        {
            let build = |proxy: Option<ureq::Proxy>| {
                let config = (self.configure)(ureq::Agent::config_builder().proxy(proxy))
                    .max_redirects(0)
                    .max_redirects_will_error(false)
                    .build();
                assemble(config, dns::AppResolver)
            };
            *cached = Some(Built {
                generation: snapshot.generation,
                proxied: build(snapshot.proxy.map(|resolved| resolved.proxy)),
                direct: build(None),
            });
        }
        let built = cached.as_ref().expect("built above");
        if direct {
            built.direct.clone()
        } else {
            built.proxied.clone()
        }
    }

    /// A GET that follows up to [`MAX_REDIRECTS`] redirects, choosing the agent (proxied or direct)
    /// for each hop's host. `headers` go to the origin the request started at (its scheme, host
    /// and port) and to no other, so a key meant for one service is not handed to wherever it
    /// redirects, nor sent in the clear when a redirect drops HTTPS. A redirect that cannot be
    /// followed (no `Location`, a malformed one) is the response itself.
    pub fn get_following(
        &self,
        url: &str,
        headers: &[(&str, &str)],
    ) -> Result<Response<ureq::Body>, ureq::Error> {
        self.follow(url, headers, false)
    }

    /// [`get_following`](Self::get_following) for a HEAD request.
    pub fn head_following(&self, url: &str) -> Result<Response<ureq::Body>, ureq::Error> {
        self.follow(url, &[], true)
    }

    fn follow(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        head: bool,
    ) -> Result<Response<ureq::Body>, ureq::Error> {
        let mut current = url.to_owned();
        for _ in 0..=MAX_REDIRECTS {
            let agent = self.get_for(&current);
            let mut request = if head {
                agent.head(&current)
            } else {
                agent.get(&current)
            };
            if same_origin(url, &current) {
                for &(name, value) in headers {
                    request = request.header(name, value);
                }
            }
            let response = request.call()?;
            if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
                return Ok(response);
            }
            let next = response
                .headers()
                .get("location")
                .and_then(|value| value.to_str().ok())
                .and_then(|location| resolve_location(&current, location));
            match next {
                Some(next) => current = next,
                None => return Ok(response),
            }
        }
        Err(ureq::Error::TooManyRedirects)
    }
}

/// Whether `a` and `b` share their scheme, host and port (the default one when none is written):
/// what a browser calls an origin. A URL that does not parse shares no origin.
fn same_origin(a: &str, b: &str) -> bool {
    fn origin(url: &str) -> Option<(String, String, u16)> {
        let uri: Uri = url.parse().ok()?;
        let scheme = uri.scheme_str()?.to_ascii_lowercase();
        let authority = uri.authority()?;
        // The port as written: the parser takes any digits but gives no number past 65535, and
        // such a URL shares no origin.
        let written = authority.as_str().rsplit('@').next().unwrap_or_default();
        let port = match (written.strip_prefix(authority.host()), scheme.as_str()) {
            (Some(""), "https") => 443,
            (Some(""), "http") => 80,
            (Some(rest), _) if !rest.is_empty() => rest.strip_prefix(':')?.parse().ok()?,
            _ => return None,
        };
        Some((scheme, authority.host().to_ascii_lowercase(), port))
    }
    origin(a).is_some_and(|a| origin(b) == Some(a))
}

/// `location` as an absolute URL, resolved against the page `base` it came from as RFC 3986
/// section 5.2 says, which is what a browser or `curl` sends: dot segments are removed and a
/// fragment is dropped. `None` for an empty or unparsable `Location`.
fn resolve_location(base: &str, location: &str) -> Option<String> {
    let base: Uri = base.parse().ok()?;
    let (base_scheme, base_authority) = (base.scheme_str()?, base.authority()?);
    let location = location.trim();
    if location.is_empty() {
        return None;
    }
    let reference = location.split('#').next().unwrap_or_default();
    let with_authority = if reference.starts_with("http://") || reference.starts_with("https://") {
        Some(reference.to_owned())
    } else if reference.starts_with("//") {
        Some(format!("{base_scheme}:{reference}"))
    } else {
        None
    };
    let (scheme, authority, path, query) = match with_authority {
        Some(text) => {
            let uri: Uri = text.parse().ok()?;
            (
                uri.scheme_str()?.to_owned(),
                uri.authority()?.to_string(),
                remove_dot_segments(uri.path()),
                uri.query().map(str::to_owned),
            )
        }
        None => {
            let (path, query) = match reference.split_once('?') {
                Some((path, query)) => (path, Some(query.to_owned())),
                None => (reference, None),
            };
            let (path, query) = if path.is_empty() {
                // Only a query (or a fragment): the same page, with the query it names.
                (
                    base.path().to_owned(),
                    query.or(base.query().map(str::to_owned)),
                )
            } else if path.starts_with('/') {
                (remove_dot_segments(path), query)
            } else {
                // Beside the page: its path up to the last slash, then the reference.
                let directory = &base.path()[..base.path().rfind('/').map_or(0, |slash| slash + 1)];
                (remove_dot_segments(&format!("{directory}{path}")), query)
            };
            (
                base_scheme.to_owned(),
                base_authority.to_string(),
                path,
                query,
            )
        }
    };
    let url = match query {
        Some(query) => format!("{scheme}://{authority}{path}?{query}"),
        None => format!("{scheme}://{authority}{path}"),
    };
    url.parse::<Uri>().is_ok().then_some(url)
}

/// RFC 3986 section 5.2.4 for a path that starts with `/`: `.` goes, `..` takes the segment
/// before it (never going above the root), and a path that ends in either ends in a slash.
fn remove_dot_segments(path: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut segments = path.strip_prefix('/').unwrap_or(path).split('/').peekable();
    while let Some(segment) = segments.next() {
        let last = segments.peek().is_none();
        match segment {
            "." => {}
            ".." => {
                kept.pop();
            }
            _ => kept.push(segment),
        }
        if last && matches!(segment, "." | "..") {
            kept.push("");
        }
    }
    format!("/{}", kept.join("/"))
}

#[cfg(test)]
mod tests {
    use super::{FollowingAgent, resolve_location, same_origin};

    #[test]
    fn headers_follow_a_redirect_only_within_one_origin() {
        assert!(same_origin(
            "https://a.example/x",
            "https://A.example:443/y?z"
        ));
        assert!(same_origin("http://a.example/", "http://a.example:80/"));
        // A downgrade, another port or another host is another origin.
        assert!(!same_origin("https://a.example/", "http://a.example/"));
        assert!(!same_origin(
            "https://a.example/",
            "https://a.example:8443/"
        ));
        assert!(!same_origin("https://a.example/", "https://b.example/"));
        assert!(!same_origin("https://a.example/", "not a url"));
        assert!(!same_origin(
            "https://a.example/",
            "https://a.example:99999/"
        ));
    }

    #[test]
    fn a_redirect_to_another_port_of_the_same_host_gets_no_headers() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let read_request = |stream: &mut std::net::TcpStream| {
            let mut request = [0_u8; 2048];
            let read = stream.read(&mut request).unwrap();
            String::from_utf8_lossy(&request[..read]).to_lowercase()
        };
        let second = TcpListener::bind("127.0.0.1:0").unwrap();
        let target = format!("http://{}/next", second.local_addr().unwrap());
        let first = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/start", first.local_addr().unwrap());
        let first_server = std::thread::spawn(move || {
            let (mut stream, _) = first.accept().unwrap();
            let request = read_request(&mut stream);
            write!(stream, "HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
            request
        });
        let second_server = std::thread::spawn(move || {
            let (mut stream, _) = second.accept().unwrap();
            let request = read_request(&mut stream);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .unwrap();
            request
        });
        let agent = FollowingAgent::new(|config| config.http_status_as_error(false));
        let response = agent.get_following(&url, &[("X-Key", "k3y")]).unwrap();
        assert_eq!(response.status().as_u16(), 200);
        assert!(first_server.join().unwrap().contains("x-key: k3y"));
        assert!(!second_server.join().unwrap().contains("x-key"));
    }

    /// RFC 3986 section 5.4: the examples that resolve against one base, for the schemes this
    /// client speaks. `//g` and `` are the two places it differs: an authority-only URL gets its
    /// `/`, and an empty `Location` is no redirect at all.
    #[test]
    fn a_location_resolves_as_rfc_3986_says() {
        let base = "http://a/b/c/d;p?q";
        for (location, expected) in [
            ("http://g", Some("http://g/")),
            ("g", Some("http://a/b/c/g")),
            ("./g", Some("http://a/b/c/g")),
            ("g/", Some("http://a/b/c/g/")),
            ("/g", Some("http://a/g")),
            ("//g", Some("http://g/")),
            ("?y", Some("http://a/b/c/d;p?y")),
            ("g?y", Some("http://a/b/c/g?y")),
            ("#s", Some("http://a/b/c/d;p?q")),
            ("g#s", Some("http://a/b/c/g")),
            ("g?y#s", Some("http://a/b/c/g?y")),
            (";x", Some("http://a/b/c/;x")),
            ("g;x", Some("http://a/b/c/g;x")),
            ("g;x?y#s", Some("http://a/b/c/g;x?y")),
            ("", None),
            (".", Some("http://a/b/c/")),
            ("./", Some("http://a/b/c/")),
            ("..", Some("http://a/b/")),
            ("../", Some("http://a/b/")),
            ("../g", Some("http://a/b/g")),
            ("../..", Some("http://a/")),
            ("../../", Some("http://a/")),
            ("../../g", Some("http://a/g")),
            ("../../../g", Some("http://a/g")),
            ("../../../../g", Some("http://a/g")),
            ("/./g", Some("http://a/g")),
            ("/../g", Some("http://a/g")),
            ("g.", Some("http://a/b/c/g.")),
            (".g", Some("http://a/b/c/.g")),
            ("g..", Some("http://a/b/c/g..")),
            ("..g", Some("http://a/b/c/..g")),
            ("./../g", Some("http://a/b/g")),
            ("./g/.", Some("http://a/b/c/g/")),
            ("g/./h", Some("http://a/b/c/g/h")),
            ("g/../h", Some("http://a/b/c/h")),
            ("g;x=1/./y", Some("http://a/b/c/g;x=1/y")),
            ("g;x=1/../y", Some("http://a/b/c/y")),
            ("g?y/./x", Some("http://a/b/c/g?y/./x")),
            ("g?y/../x", Some("http://a/b/c/g?y/../x")),
            ("g#s/./x", Some("http://a/b/c/g")),
            ("g#s/../x", Some("http://a/b/c/g")),
            ("http://bad host/", None),
        ] {
            assert_eq!(
                resolve_location(base, location).as_deref(),
                expected,
                "{location:?}"
            );
        }
    }

    #[test]
    fn a_parent_reference_does_not_leave_dot_segments_in_the_request() {
        let resolved = resolve_location("http://127.0.0.1:9/a/start", "../final");
        assert_eq!(resolved.as_deref(), Some("http://127.0.0.1:9/final"));
        // The scheme, the port and the page's own query are kept where the location leaves them.
        let base = "https://api.example.com:8443/v1/items?page=2";
        assert_eq!(
            resolve_location(base, "next").as_deref(),
            Some("https://api.example.com:8443/v1/next")
        );
        assert_eq!(
            resolve_location(base, "?page=3").as_deref(),
            Some("https://api.example.com:8443/v1/items?page=3")
        );
        assert_eq!(
            resolve_location(base, "//cdn.example/x/../y").as_deref(),
            Some("https://cdn.example/y")
        );
        assert_eq!(
            resolve_location("http://a", "g").as_deref(),
            Some("http://a/g")
        );
    }
}
